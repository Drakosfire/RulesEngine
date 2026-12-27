//! Controls-only replay. The host supplies positions, immunity, rolls and the ordered
//! turn stream. A choice belongs to a cast recipient, never to the spell program.
use super::*;
use std::collections::BTreeMap;

fn flag(v: &Value) -> Result<bool> {
    v.as_bool().ok_or(InvalidRequest)
}

fn save(step: &Value, dc: u32, roll: &Value) -> Result<bool> {
    check(roll.as_object().is_some_and(|r| r.len() == 3))?;
    let face = num(&roll["face"])?;
    let bonus: i32 = unpack(&roll["modifier"])?;
    check((1..=20).contains(&face))?;
    saved(
        &roll["ability"],
        &step["ability"],
        i64::from(face) + i64::from(bonus),
        dc,
    )
}

fn consequence(active: &BTreeMap<&str, &str>, step: &Value, e: &Value) -> Result<Value> {
    let definition = |id: &str| {
        active.get(id).map(|choice| {
            if step["definition"].is_object() {
                &step["definition"]
            } else {
                &step["conditions"][*choice]
            }
        })
    };
    let who = key(&e["actor"])?;
    if e["kind"] == "check" {
        let sense = key(&e["requires"])?;
        let fails = definition(who).is_some_and(|term| term["fails_checks_requiring"] == sense);
        let penalty = definition(who)
            .is_some_and(|term| term["ability_check_modifiers"] == json!(["disadvantage"]));
        let adv = e.get("advantage").map(flag).transpose()?.unwrap_or(false);
        let dis = penalty
            || e.get("disadvantage")
                .map(flag)
                .transpose()?
                .unwrap_or(false);
        return Ok(json!({"automatic_failure":fails,"mode":match (adv,dis) {
            (true,false)=>"advantage",(false,true)=>"disadvantage",_=>"normal"}}));
    }
    let affected = |id: &str, mode: &str| -> Result<bool> {
        match definition(id) {
            None => Ok(false),
            Some(term) => Ok(list(&term["attack_roll_modifiers"])?
                .iter()
                .any(|m| m == mode)),
        }
    };
    let advantage = flag(&e["advantage"])? || affected(key(&e["against"])?, "incoming_advantage")?;
    let disadvantage = flag(&e["disadvantage"])? || affected(who, "outgoing_disadvantage")?;
    let mode = match (advantage, disadvantage) {
        (true, false) => "advantage",
        (false, true) => "disadvantage",
        _ => "normal",
    };
    Ok(json!({"mode":mode}))
}

pub(super) fn evaluate_terms(
    p: &Value,
    q: &Value,
    ports: &Value,
    mut apply: impl FnMut(&str, &Value, u32, bool) -> Result<Value>,
) -> Result<Value> {
    let step = &ports["entry"];
    let grant = &ports["grant"];
    let damage = &ports["pool"];
    let retry = &ports["retry"];
    outcomes::recipients(p, q, step)?;
    let source = key(&q["cast"])?;
    let caster = key(&q["caster"])?;
    let dc = num(&q["grant"]["dc"])?;
    let mut at = num(&q["start"])?;
    let clock = &grant["clock"];
    let expires = if grant.is_null() || clock["until"] == "end_caster_next_turn" {
        None
    } else {
        Some(
            at.checked_add(num(&clock["rounds"])?)
                .ok_or(InvalidRequest)?,
        )
    };
    let maintained = flag(&p["concentration"])?;
    let mut focus = q["concentration"].clone();
    check(focus.is_null() || key(&focus)? != source)?;
    if maintained {
        focus = json!(source);
    }
    let mut active = BTreeMap::new();
    let mut applied = BTreeMap::new();
    let mut independent = BTreeMap::new();
    let rows = list(&q["selected"])?;
    check(dc > 0)?;
    // Settle all initial saves before running either consequence.
    for row in rows {
        let who = key(&row["actor"])?;
        if grant["conditions"].is_null() {
            check(row.as_object().is_some_and(|fields| {
                fields.keys().all(|k| {
                    matches!(
                        k.as_str(),
                        "actor" | "roll" | "visible" | "distance" | "immunities" | "independent"
                    )
                })
            }))?;
            // This probe does not schedule a caster's own damage concentration check.
            check(who != caster || damage.is_null() || focus.is_null())?;
        }
        check(q["actors"][who]["state"]["target"] == who && !applied.contains_key(who))?;
        let term = if grant["conditions"].is_object() {
            grant["conditions"]
                .get(key(&row["choice"])?)
                .ok_or(InvalidRequest)?
        } else {
            check(row.get("choice").is_none())?;
            &grant["definition"]
        };
        let choice = if grant.is_null() {
            None
        } else if term["id"].is_string() {
            Some(key(&term["id"])?)
        } else {
            Some(key(&row["choice"])?)
        };
        let other: Set<String> = unpack(&row["independent"])?;
        check(!other.contains(source) && other.iter().all(|id| !id.trim().is_empty()))?;
        independent.insert(who, other);
        let immune: Set<String> = unpack(&row["immunities"])?;
        let roll = &row["roll"];
        let passed = if let Some(total) = roll.get("total") {
            // The prior host may supply an adjudicated total instead of faces.
            check(
                matches!(
                    step["subject"]["kind"].as_str(),
                    Some("event_source" | "center")
                ) && roll.as_object().is_some_and(|r| r.len() == 2),
            )?;
            saved(
                &roll["ability"],
                &step["ability"],
                i64::from(unpack::<i32>(total)?),
                dc,
            )?
        } else {
            save(step, dc, roll)?
        };
        let blocked = choice.is_some_and(|id| {
            (grant["conditions"].is_object() || term["name"].is_string()) && immune.contains(id)
        });
        if let Some(id) = choice.filter(|_| !blocked && !passed) {
            active.insert(who, id);
        }
        applied.insert(
            who,
            json!({"choice":choice,"success":passed,"immune":blocked,
            "lost":if !blocked && !passed { &term["lost"] } else {&Value::Null}}),
        );
    }
    check(applied.contains_key(key(&q["target"])?))?;
    let mut impacts = vec![];
    if damage.is_object() {
        let total = outcomes::roll(p, q, damage, &q["damage"])?;
        for (who, result) in &applied {
            let amount = if result["success"] == true && damage["divisor"].is_null() {
                0
            } else if result["success"] == true {
                total
                    .checked_div(num(&damage["divisor"])?)
                    .ok_or(InvalidArtifact)?
            } else {
                total
            };
            impacts.push(apply(who, damage, amount, result["success"] != true)?);
        }
    } else {
        check(q.get("damage").is_none())?;
    }
    let audience: Vec<_> = applied
        .keys()
        .filter(|id| ports["audience"] == "recipient" && active.contains_key(**id))
        .copied()
        .collect();
    let mut seen = Set::new();
    let mut retries = Set::new();
    let mut trace = vec![];
    for e in list(&q["events"])? {
        let tick = num(&e["tick"])?;
        let who = key(&e["actor"])?;
        check(tick >= at && seen.insert(key(&e["id"])?))?;
        at = tick;
        if expires.is_some_and(|end| at >= end) {
            active.clear();
        }
        let kind = key(&e["kind"])?;
        if kind == "turn_end" {
            check(
                retries.insert((who, tick))
                    && e.get("choice").is_none()
                    && (who == caster || q["actors"][who]["state"]["target"] == who),
            )?;
        }
        let due = kind == "turn_end" && active.contains_key(who) && !retry.is_null();
        check(due == e.get("roll").is_some())?;
        let repeat = ports["on_repeat_failure"] == "pool";
        check(e.get("damage").is_none() || (due && repeat))?;
        let result = match kind {
            "caster_next_turn_end" => {
                check(
                    who == caster
                        && clock["until"] == "end_caster_next_turn"
                        && e["cast"] == source,
                )?;
                active.clear();
                Value::Null
            }
            "turn_end" if due => {
                check(e["cast"] == source)?;
                let success = save(step, dc, &e["roll"])?;
                if success {
                    check(e.get("damage").is_none())?;
                    if retry["success"] == "cast" {
                        active.clear();
                    } else {
                        active.remove(who);
                    }
                } else if repeat {
                    let n = outcomes::roll(p, q, damage, &e["damage"])?;
                    impacts.push(apply(who, damage, n, true)?);
                }
                json!({"success":success})
            }
            "turn_end" | "elapsed" => Value::Null,
            "concentration_end" => {
                check(who == caster && e["cast"] == focus && focus.is_string())?;
                if maintained {
                    active.clear();
                }
                focus = Value::Null;
                Value::Null
            }
            "attack" | "check" => {
                check(who == caster || q["actors"][who]["state"]["target"] == who)?;
                if kind == "attack" {
                    let defender = key(&e["against"])?;
                    check(
                        defender == caster || q["actors"][defender]["state"]["target"] == defender,
                    )?;
                }
                consequence(&active, grant, e)?
            }
            _ => return Err(InvalidRequest),
        };
        if maintained && active.is_empty() {
            focus = Value::Null;
        }
        trace.push(json!({"id":e["id"],"result":result,"active":active}));
    }
    if maintained && active.is_empty() {
        focus = Value::Null;
    }
    Ok(
        json!({"cast":source,"program":hash(p),"expires":expires,"dc":dc,"applied":applied,
              "active":active,"independent":independent,"concentration":focus,"trace":trace,"impacts":impacts,"initial_audience":audience}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn resolve(p: &Value, q: &Value) -> Result<Value> {
        evaluate_terms(p, q, &p["ports"]["save"], |_, _, _, _| panic!("no pool"))
    }
    #[test]
    fn fixed_and_maintained_use_the_same_grant() {
        let mut p = json!({"feet":60,"duration":{"rounds":2},"concentration":false,
            "ports":{"save":{"entry":{"ability":"Wisdom","subject":{"kind":"selected","visible":false}},
            "grant":{"clock":{"rounds":2},"conditions":{"x":{"lost":"hearing","attack_roll_modifiers":[]}}}}}});
        let mut q = json!({"cast":"g","caster":"a","target":"b","concentration":"old","start":0,
            "grant":{"dc":14},"actors":{"b":{"state":{"target":"b"}}},
            "selected":[{"actor":"b","choice":"x","distance":50,"immunities":[],"independent":[],
            "roll":{"ability":"Wisdom","face":12,"modifier":1}}],
            "events":[{"id":"1","tick":1,"actor":"b","kind":"turn_end"}]});
        let r = resolve(&p, &q).unwrap();
        assert_eq!(r["active"]["b"], "x");
        assert_eq!(r["concentration"], "old");
        p["concentration"] = json!(true);
        assert_eq!(resolve(&p, &q).unwrap()["concentration"], "g");
        q["events"][0] =
            json!({"id":"1","tick":1,"actor":"a","kind":"concentration_end","cast":"g"});
        assert_eq!(resolve(&p, &q).unwrap()["active"], json!({}));
        q["events"][0]["tick"] = json!(2);
        q["events"][0]["kind"] = json!("elapsed");
        assert_eq!(resolve(&p, &q).unwrap()["concentration"], Value::Null);
    }

    #[test]
    fn blind_immunity_cannot_cancel_the_pool() {
        let mut p = json!({"feet":60,"concentration":false,"level":1,"ports":{"save":{
            "entry":{"ability":"Wisdom","subject":{"kind":"single","visible":true}},
            "pool":{"count":1,"sides":6,"growth":{"basis":"fixed","base":1},"divisor":2},
            "grant":{"definition":{"name":"condition","id":"x"},"clock":{"rounds":2}}}}});
        let mut q = json!({"cast":"g","caster":"a","target":"b","start":0,"slot":1,"damage":[5],
            "grant":{"dc":14},"actors":{"b":{"state":{"target":"b"}}},
            "selected":[{"actor":"b","distance":50,"visible":true,"immunities":["x"],"independent":[],
            "roll":{"ability":"Wisdom","face":12,"modifier":1}}],"events":[]});
        let apply = |_: &str, _: &Value, n, _| Ok(json!(n));
        let r = evaluate_terms(&p, &q, &p["ports"]["save"], apply).unwrap();
        assert_eq!(r["impacts"], json!([5]));
        assert_eq!(r["active"], json!({}));
        q["selected"][0]["immunities"] = json!([]);
        assert_eq!(
            evaluate_terms(&p, &q, &p["ports"]["save"], apply).unwrap()["active"]["b"],
            "x"
        );
        p["ports"]["save"].as_object_mut().unwrap().remove("pool");
        assert!(resolve(&p, &q).is_err());
        q.as_object_mut().unwrap().remove("damage");
        assert_eq!(resolve(&p, &q).unwrap()["active"]["b"], "x");
    }
    #[test]
    fn check_modifiers_cancel_without_conferring_sensory_failure() {
        let active = BTreeMap::from([("b", "effect")]);
        let term = json!({"definition":{"ability_check_modifiers":["disadvantage"]}});
        let e = json!({"actor":"b","kind":"check","requires":"sight","advantage":true});
        assert_eq!(
            consequence(&active, &term, &e).unwrap(),
            json!({"automatic_failure":false,"mode":"normal"})
        );
    }
}
