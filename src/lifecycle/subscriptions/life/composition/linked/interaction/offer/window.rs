//! A single decision expires when the triggering snapshot changes.
use super::*;

pub(super) fn observed<'a>(programs: &'a Value, q: &'a Value) -> Result<Sources<'a>> {
    let mut sources = Sources::new();
    for x in list(&q["sources"])? {
        let rule = programs.get(key(&x["action"])?).ok_or(InvalidRequest)?;
        let t = &rule["ports"]["subscriptions"];
        // Only supported active source kinds with their original observations.
        check(
            (t["context"].is_object() || t["enclosure"].is_object())
                && t.as_object().is_some_and(|o| o.len() == 1)
                && x["revision"] == q["revision"]
                && num(&x["start"])? <= num(&q["tick"])?,
        )?;
        let until = num(&x["start"])?
            .checked_add(num(&rule["duration"]["rounds"])?)
            .ok_or(InvalidRequest)?;
        let field = bind(rule, x, until, &q["actors"])?;
        check(
            (field.permanent || num(&q["tick"])? < field.expiry)
                && sources.insert(field.id, field).is_none(),
        )?;
    }
    for x in list(&q["sources"])? {
        context::attach(&mut sources, x)?;
    }
    Ok(sources)
}
pub(super) fn ready(t: &Value, q: &Value, sources: &Sources) -> Result<bool> {
    let who = key(&q["recipient"])?;
    let a = &q["actors"][who];
    check(
        q["owner"] != who
            && a["state"]["target"] == who
            && a["actor"]["scope"] != "object"
            && num(&a["state"]["hp"])? > 0
            && a["actor"]["dead"] != true,
    )?;
    let gate = &t["recipient"];
    if gate["ally"] == true {
        check(q["ally"] == true)?;
    }
    if gate["willing"] == true {
        check(
            q["willing"] == true
                && list(&gate["any_signal"])?
                    .iter()
                    .any(|s| s.as_str().is_some_and(|k| q["observed"][k] == true)),
        )?;
    }
    let reaction = &q["ledger"]["reactions"][who];
    let own = num(&reaction["start"])?;
    let prev = num(&reaction["last"])?;
    check(own <= num(&q["turn"])? && prev <= num(&q["cursor"])? && t["action"] == "Reaction")?;
    let event = json!({"kind":"perform","actor":who,"action":t["action"],"turn":q["turn"]});
    let mut spent = Set::new();
    if t["cost"]["activation"] == "spend" {
        let owner = key(&q["owner"])?;
        let action = key(&t["cost"]["action"])?;
        if q["ledger"]["available"]["Action"] == false {
            spent.insert((owner.to_owned(), num(&q["turn"])?, "Action".into()));
        }
        check(context::allow(
            sources,
            &json!({"kind":"perform","actor":owner,"action":action,"turn":q["turn"]}),
            &spent,
        )?)?;
    }
    Ok(flag(&a["can_react"])?
        && crate::action_factory::reaction::unused(prev.into(), own.into())
        && context::allow(sources, &event, &spent)?)
}
pub(super) fn close(q: &Value, mut ledger: Value, used: bool) -> Result<Value> {
    let revision = num(&q["revision"])?.checked_add(1).ok_or(InvalidRequest)?;
    let cursor = num(&q["cursor"])?.checked_add(1).ok_or(InvalidRequest)?;
    ledger["revision"] = json!(revision);
    ledger["cursor"] = json!(cursor);
    ledger["resolved"]
        .as_array_mut()
        .ok_or(InvalidRequest)?
        .push(q["event"].clone());
    if used {
        ledger["reactions"][key(&q["recipient"])?]["last"] = json!(cursor);
    }
    Ok(ledger)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_recipient_pays_across_other_turns() {
        let t =
            json!({"recipient":{"willing":true,"any_signal":["hear","see"]},"action":"Reaction"});
        let mut q = json!({"turn":7,"owner":"a","event":"e","revision":3,"cursor":9,"recipient":"b","willing":true,"observed":{"hear":true},
 "actors":{"b":{"state":{"target":"b","hp":2},"can_react":true}},"ledger":{"resolved":[],"reactions":{"a":{"last":1},"b":{"start":5,"last":4}}}});
        let sources = Sources::new();
        assert!(ready(&t, &q, &sources).unwrap());
        let paid = close(&q, q["ledger"].clone(), true).unwrap();
        assert_eq!(paid["reactions"]["a"]["last"], 1);
        assert_eq!(paid["reactions"]["b"]["last"], 10);
        q["ledger"] = paid;
        q["cursor"] = json!(10);
        q["turn"] = json!(10);
        assert!(!ready(&t, &q, &sources).unwrap());
        q["observed"]["hear"] = json!(false);
        assert!(ready(&t, &q, &sources).is_err());
    }
}
