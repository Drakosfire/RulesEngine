//! A bounded offer owns one price. Only the installed child resolves a strike.
use super::*;

pub(in super::super::super::super) fn child<'a>(
    terms: &Value,
    programs: &'a Value,
) -> Result<&'a Value> {
    profile::exact(terms, &["cost", "sequence"])?;
    let seq = &terms["sequence"];
    profile::exact(seq, &["owner", "child", "count", "sha256"])?;
    let child = &programs[key(&seq["child"])?];
    let offer = &child["ports"]["offer"];
    check(
        child["schema"] == "h4.action/1"
            && child["held"] == json!([])
            && child.get("steps").is_none()
            && child["ports"].as_object().is_some_and(|p| p.len() == 1)
            && hash(child) == key(&seq["sha256"])?
            && (2..=10000).contains(&num(&seq["count"])?)
            && key(&offer["profile"]["owner"])? == key(&seq["owner"])?
            && offer["cost"] == terms["cost"],
    )?;
    Ok(offer)
}

pub(super) fn execute(
    frame: (&Life, &Policy),
    pin: &str,
    terms: &Value,
    q: &Value,
    programs: &Value,
) -> Result<Value> {
    let offer = child(terms, programs)?;
    let seq = &terms["sequence"];
    let count = num(&seq["count"])? as usize;
    let finish = flag(&q["finish"])?;
    let uses = list(&q["uses"])?;
    check(!uses.is_empty() && uses.len() <= count && (!finish || uses.len() < count))?;
    let mut base = q.clone();
    let map = base.as_object_mut().ok_or(InvalidRequest)?;
    for k in ["target", "observed", "answers"] {
        check(!map.contains_key(k))?;
    }
    map.remove("uses");
    map.remove("finish");
    let mut actors = map.remove("actors").ok_or(InvalidRequest)?;
    let owner = key(&q["owner"])?;
    let mut strikes = Vec::new();
    let mut context = hash(&json!([pin, base, terms]));
    for (index, item) in uses.iter().enumerate() {
        profile::exact(item, &["target", "observed", "answers"])?;
        let target = key(&item["target"])?;
        check(target != owner)?;
        let mut one = base.clone();
        // A future target must not change the request for an earlier roll.
        one["actors"] = json!({(owner):actors[owner],(target):actors[target]});
        one["event"] = json!(hash(&json!([q["event"], index])));
        for k in ["target", "observed", "answers"] {
            one[k] = item[k].clone();
        }
        let outcome = profile::roll(frame, &context, offer, &one)?;
        if outcome["status"] == "ask" {
            check(index + 1 == uses.len() && !finish)?;
            return Ok(outcome);
        }
        check(outcome["status"] == "rolled")?;
        let strike = outcome["strike"].clone();
        if let Some(after) = strike.get("after") {
            actors[target] = after.clone();
        }
        context = hash(&json!([context, item, strike]));
        strikes.push(strike);
    }
    if strikes.len() < count && !finish {
        return Ok(json!({"status":"continue","remaining":count-strikes.len(),"strikes":strikes}));
    }
    let cost = &terms["cost"];
    let ledger = profile::pay(q, cost)?;
    Ok(json!({"status":"settled","strikes":strikes,"ledger":ledger,"debit":cost}))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms() -> (Value, Value) {
        let cost = json!({"pool":"energy","amount":3});
        let p = json!({"schema":"h4.action/1","held":[],"ports":{"offer":{"profile":{"owner":"station"},"cost":cost}}});
        (
            json!({"sequence":{"owner":"station","child":"beam","sha256":hash(&p),"count":5},"cost":cost}),
            json!({"beam":p}),
        )
    }

    #[test]
    fn grant_needs_a_bound_program_on_the_same_owner() {
        let (t, ps) = terms();
        assert_eq!(child(&t, &ps).unwrap(), &ps["beam"]["ports"]["offer"]);
        for (path, value) in [
            ("/sequence/count", json!(0)),
            ("/sequence/count", json!(1)),
            ("/sequence/count", json!(-1)),
            ("/sequence/count", json!(2.5)),
            ("/sequence/owner", json!("other")),
            ("/sequence/child", json!("other")),
            ("/sequence/sha256", json!("changed")),
            ("/cost/amount", json!(1)),
        ] {
            let mut changed = t.clone();
            *changed.pointer_mut(path).unwrap() = value;
            assert!(child(&changed, &ps).is_err(), "{path}");
        }
        let mut held = ps.clone();
        held["beam"]["held"] = json!(["form"]);
        let mut refreshed = t.clone();
        refreshed["sequence"]["sha256"] = json!(hash(&held["beam"]));
        assert!(child(&refreshed, &held).is_err());
    }

    #[test]
    fn parent_payment_preserves_prior_ledger_and_other_actors() {
        let (t, _) = terms();
        let q = json!({"owner":"pilot","event":"volley","revision":7,"cursor":11,"ledger":{
            "resolved":["other"],"pools":{"pilot":{"energy":4},"other":{"energy":9}}}});
        let after = profile::pay(&q, &t["cost"]).unwrap();
        assert_eq!(
            after["pools"],
            json!({"pilot":{"energy":1},"other":{"energy":9}})
        );
        assert_eq!(after["resolved"], json!(["other", "volley"]));
        assert_eq!(after["cursor"], 12);
        assert_eq!(q["ledger"]["pools"]["pilot"]["energy"], 4);
        let mut exhausted = q;
        exhausted["ledger"] = after;
        assert!(profile::pay(&exhausted, &t["cost"]).is_err());
    }
}
