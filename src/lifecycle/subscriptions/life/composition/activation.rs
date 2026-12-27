//! Eligibility is independent of the effect. A timing-only probe cannot settle.
use super::*;

pub(super) fn authorize(pin: &str, id: &str, p: &Value, q: &Value) -> Result<Value> {
    let c = &q["casting"];
    let mode = key(&c["mode"])?;
    let a = &p["activation"][mode];
    let grant = &q["grant"];
    let caster = key(&q["caster"])?;
    check(
        a.is_object()
            && q["revision"] == q["expected"]
            && num(&q["revision"])? > 0
            && q["eligible"] == true
            && grant["actor"] == caster
            && grant["action"] == id
            && grant["level"] == p["level"]
            && c["can_act"] == true,
    )?;
    if mode == "reaction" {
        let mut term = p.clone();
        term["window"] = a["event"].clone();
        term["timing"] = a["timing"].clone();
        term["refresh"] = a["refresh"].clone();
        term["recipient"] = json!("event_source");
        return payment(pin, id, &term, q);
    }
    check(c["actor"] == caster && c["available"] == true)?;
    let turn = key(&c["turn"])?;
    let ritual = mode == "ritual";
    let mut receipt = if ritual {
        check(
            grant["prepared"] == true
                && a["prepared"] == true
                && a["slots"] == 0
                && q["slot"] == 0
                && p.get("material").is_none(),
        )?;
        json!({"spent":0,"effective_level":p["level"]})
    } else {
        payment(pin, id, p, q)?
    };
    let mut trigger = Value::Null;
    if a["after"] == "hit" {
        let e = &c["previous"];
        let kind = key(&e["kind"])?;
        check(
            e["turn"] == turn
                && e["revision"] == q["revision"]
                && e["actor"] == caster
                && e["hit"] == true
                && e["target"] == q["target"]
                && e["immediate"] == true
                && (a["creature"] == false || e["creature"] == true)
                && list(&a["kinds"])?
                    .iter()
                    .any(|x| x == kind || (x == "weapon" && kind == "melee_weapon")),
        )?;
        trigger = json!(key(&e["id"])?);
    }
    let turns = num(&a["turns"])?;
    let began = num(&c["began"])?;
    let elapsed = num(&q["start"])?.checked_sub(began).ok_or(InvalidRequest)?;
    if turns == 0 {
        check(elapsed == 0 && c.get("progress").is_none())?;
    } else {
        let source = key(&q["cast"])?;
        check(a["focus"] == true && !source.is_empty() && elapsed <= turns)?;
        let log = list(&c["progress"])?;
        let mut seen = Set::new();
        for (i, event) in log.iter().enumerate() {
            let offset = u32::try_from(i).map_err(|_| InvalidRequest)?;
            check(
                offset < turns
                    && event["actor"] == caster
                    && event["source"] == source
                    && num(&event["tick"])? == began.checked_add(offset).ok_or(InvalidRequest)?
                    && seen.insert(key(&event["turn"])?),
            )?;
            let magic = event["magic"].as_bool().ok_or(InvalidRequest)?;
            let focus = event["maintained"].as_bool().ok_or(InvalidRequest)?;
            if !magic || !focus {
                check(i + 1 == log.len() && elapsed == offset)?;
                return Ok(json!({"phase":"interrupted","spent":0,"restart":true,"source":source}));
            }
        }
        check(log.len() == elapsed as usize)?;
        if elapsed < turns {
            return Ok(
                json!({"phase":"casting","spent":0,"remaining_turns":turns-elapsed,"source":source}),
            );
        }
    }
    receipt["activation"] = json!({"mode":mode,"action":a["action"],"turn":turn,"event":trigger,
       "elapsed":elapsed,"completed":q["start"]});
    Ok(receipt)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pair() -> (Value, Value) {
        (
            json!({"level":1,"price":1,"turn_limit":1,
    "activation":{"bonus":{"action":"Bonus Action","turns":0,"after":"hit","creature":true,"kinds":["weapon"]},
    "ritual":{"action":"Magic","turns":2,"focus":true,"slots":0,"prepared":true}}}),
            json!({"action":"x","cast":"z","caster":"c","target":"a","revision":1,"expected":1,"eligible":true,
     "grant":{"action":"x","actor":"c","level":1,"usage":"spell_slots","pools":{"1":2},"dc":14,"prepared":true},
     "casting":{"actor":"c","turn":"t","mode":"bonus","began":0,"available":true,"can_act":true,
       "previous":{"id":"hit","actor":"c","turn":"t","kind":"melee_weapon","target":"a","immediate":true,"creature":true,"revision":1,"hit":true}},
     "start":0,"slot":1,"ledger":{"turn_spends":0,"authorized_pools":["1"],"remaining":{"1":2}}}),
        )
    }
    #[test]
    fn own_turn_and_hit_must_match() {
        let (p, q) = pair();
        assert_eq!(authorize("", "x", &p, &q).unwrap()["spent"], 1);
        for field in [
            "actor",
            "turn",
            "target",
            "immediate",
            "revision",
            "hit",
            "creature",
            "kind",
        ] {
            let mut bad = q.clone();
            bad["casting"]["previous"][field] = Value::Null;
            assert!(authorize("", "x", &p, &bad).is_err());
        }
    }
    #[test]
    fn no_free_completion_or_slot_on_loss() {
        let (p, mut q) = pair();
        q["casting"]["mode"] = json!("ritual");
        q["slot"] = json!(0);
        q["casting"]["progress"] =
            json!([{"tick":0,"actor":"c","turn":"t","source":"z","magic":true,"maintained":false}]);
        assert_eq!(authorize("", "x", &p, &q).unwrap()["phase"], "interrupted");
        q["casting"]["progress"][0]["maintained"] = json!(true);
        q["start"] = json!(1);
        assert_eq!(authorize("", "x", &p, &q).unwrap()["phase"], "casting");
        q["start"] = json!(2);
        assert!(authorize("", "x", &p, &q).is_err());
    }
}
