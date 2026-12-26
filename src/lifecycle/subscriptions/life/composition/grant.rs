//! One paid cast. Sources and sight are local to recipients, expiry belongs to the cast.
use super::*;
use std::collections::BTreeMap;

fn recipients<'a>(p: &Value, q: &'a Value) -> Result<BTreeMap<&'a str, Set<String>>> {
    let primary = key(&q["target"])?;
    let mut recipients: BTreeMap<&str, Set<String>> = BTreeMap::new();
    if let Some(selected) = q.get("selected") {
        let mut limit = 1;
        if let Some(scale) = p.get("capacity") {
            let extra = num(&q["slot"])?
                .checked_sub(num(&scale["base_slot"])?)
                .ok_or(InvalidRequest)?;
            let base = num(&scale["base_targets"])?;
            limit = extra
                .checked_mul(num(&scale["extra_targets_per_slot"])?)
                .and_then(|x| x.checked_add(base))
                .ok_or(InvalidArtifact)?;
        }
        let rows = list(selected)?;
        check(!rows.is_empty() && rows.len() <= limit as usize && q["independent"] == json!([]))?;
        for row in rows {
            let id = key(&row["actor"])?;
            check(row["touch"] == true && q["actors"][id]["state"]["target"] == id)?;
            check(
                recipients
                    .insert(id, unpack(&row["independent"])?)
                    .is_none(),
            )?;
        }
        check(recipients.contains_key(primary))?;
    } else {
        check(p.get("capacity").is_none() && q["actors"][primary]["state"]["target"] == primary)?;
        recipients.insert(primary, unpack(&q["independent"])?);
    }
    let source = key(&q["cast"])?;
    for ids in recipients.values() {
        check(!ids.contains(source) && ids.iter().all(|s| !s.trim().is_empty()))?;
    }
    Ok(recipients)
}

pub(super) fn resolve(p: &Value, q: &Value) -> Result<Value> {
    let source = key(&q["cast"])?;
    let caster = key(&q["caster"])?;
    let independent = recipients(p, q)?;
    let mut active: Set<&str> = independent.keys().copied().collect();
    let mut trace = vec![];
    let mut at = num(&q["start"])?;
    let expiry = at
        .checked_add(num(&p["duration"]["rounds"])?)
        .ok_or(InvalidRequest)?;
    let mut seen = Set::new();
    let grant = &p["steps"][0];
    let mut after = Set::new();
    if let Some(release) = p.get("release") {
        check(release["scope"] == "cast" && release["timing"] == "after")?;
        for trigger in list(&release["events"])? {
            let kind = key(trigger)?;
            check(
                matches!(kind, "attack_roll" | "deals_damage" | "casts_spell")
                    && after.insert(kind),
            )?;
        }
        check(!after.is_empty())?;
    }
    let events = list(&q["events"])?;
    check(events.len() <= 4096)?;
    for e in events {
        let tick = num(&e["tick"])?;
        check(tick >= at && seen.insert(key(&e["id"])?))?;
        at = tick;
        if tick >= expiry {
            active.clear();
        }
        let who = key(&e["actor"])?;
        let kind = match key(&e["kind"])? {
            "concentration_end" => {
                if key(&e["cast"])? == source && who == caster && p["concentration"] == true {
                    active.clear();
                }
                "concentration_end"
            }
            "end_grant" => {
                if key(&e["cast"])? == source {
                    active.remove(who);
                }
                "end_grant"
            }
            "attack" => "attack_roll",
            k @ ("attack_roll" | "check" | "deals_damage" | "casts_spell") => k,
            _ => return Err(InvalidRequest),
        };
        // Snapshot benefits for this event before processing after-event releases.
        let mut benefits = Value::Null;
        let mut sources = independent.get(who).cloned().unwrap_or_default();
        if active.contains(who) {
            sources.insert(source.into());
        }
        if !sources.is_empty() {
            let unseen = !e["sees"].as_bool().ok_or(InvalidRequest)?;
            benefits = json!({"initiative":grant["initiative"],"concealed":grant["conceal_equipment"],
                "untargetable_by_sight":unseen && grant["prevents"]=="requires_sight",
                "outgoing":if unseen{grant["outgoing"].clone()}else{Value::Null},
                "incoming":if unseen{grant["incoming"].clone()}else{Value::Null}});
        }
        if active.contains(who) && after.contains(kind) {
            active.clear();
        }
        trace.push(
            json!({"active":!active.is_empty(),"id":e["id"],"sources":sources,
            "remaining":active,"benefits":benefits}),
        );
    }
    Ok(
        json!({"source":source,"recipient":q["target"],"until":expiry,"active":!active.is_empty(),
        "remaining":active,"trace":trace,"concentration":p["concentration"]}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_follows_event_and_only_removes_this_source() {
        let p = json!({"steps":[{"op":"grant","outgoing":"plus"}],"duration":{"rounds":3},
      "release":{"timing":"after","scope":"cast","events":["casts_spell"]},
      "capacity":{"base_slot":1,"base_targets":1,"extra_targets_per_slot":1}});
        let mut q = json!({"target":"x","caster":"z","cast":"g","start":0,"slot":2,"independent":[],
      "selected":[{"actor":"x","touch":true,"independent":[]},{"actor":"y","touch":true,"independent":["other"]}],
      "actors":{"x":{"state":{"target":"x"}},"y":{"state":{"target":"y"}}},
      "events":[{"tick":0,"actor":"x","kind":"casts_spell","id":"a","sees":false},
       {"tick":1,"actor":"y","kind":"check","id":"b","sees":false}]});
        let r = resolve(&p, &q).unwrap();
        assert_eq!(r["trace"][0]["benefits"]["outgoing"], "plus");
        assert_eq!(r["trace"][0]["remaining"], json!([]));
        assert_eq!(r["trace"][1]["sources"], json!(["other"]));
        q["slot"] = json!(1);
        assert!(resolve(&p, &q).is_err());
    }
}
