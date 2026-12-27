//! Reserve a nonspell cost on a private copy of a trusted turn ledger.
//! No reservation is durable until the caller commits a settled receipt.
use super::*;

pub(super) fn reserve(spec: &Value, q: &Value) -> Result<Value> {
    let cost = &spec["cost"];
    let who = key(&q["owner"])?;
    let owner = &q["actors"][who];
    let mut state = q["ledger"].clone();
    let turn = num(&q["turn"])?;
    check(turn > 0 && state["turn"] == turn && state["owner"] == who && owner["can_act"] == true)?;
    if cost["activation"] == "replace" {
        let attacks = &mut state["attack"];
        let class_level = num(&owner["class_level"])?;
        let mut max = num(&cost["base"])?;
        for tier in list(&cost["tiers"])? {
            if owner["class"] == tier["class"] && class_level >= num(&tier["level"])? {
                max = max.max(num(&tier["count"])?);
            }
        }
        let used = num(&attacks["used"])?;
        let cap = num(&attacks["limit"])?;
        check(
            attacks["kind"] == "Attack"
                && attacks["id"] == q["parent"]
                && key(&q["parent"]).is_ok()
                && attacks["active"] == true
                && attacks["replaceable"] == true
                && cap <= max
                && used < cap
                && q["index"] == used
                && attacks["maneuver_used"] == false,
        )?;
        attacks["used"] = json!(used + 1);
    } else {
        check(
            cost["activation"] == "spend" && q.get("index").is_none() && q.get("parent").is_none(),
        )?;
        let action = key(&cost["action"])?;
        check(state["available"][action] == true)?;
        state["available"][action] = json!(false);
    }
    if let Some(resource) = cost.get("resource") {
        let entry = &mut state["pools"][key(&resource["key"])?];
        let balance = num(&entry["remaining"])?;
        let cap = num(&resource["capacity"])?;
        let price = num(&resource["units"])?;
        check(
            entry["owner"] == who
                && entry["capacity"] == cap
                && entry["sides"] == resource["sides"]
                && price > 0
                && balance <= cap
                && price <= balance,
        )?;
        entry["remaining"] = json!(balance - price);
    }
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reservation_uses_the_active_attack_and_owned_balance() {
        let t = json!({"cost":{"activation":"replace","base":1,"tiers":[{"class":"A","level":3,"count":2}],"resource":{"key":"p","capacity":3,"sides":6,"units":1}}});
        let q = json!({"owner":"a","actors":{"a":{"class":"A","class_level":3,"can_act":true}},"turn":1,"parent":"x","index":1,
   "ledger":{"turn":1,"owner":"a","attack":{"kind":"Attack","id":"x","active":true,"replaceable":true,"limit":2,"used":1,"maneuver_used":false},
   "pools":{"p":{"owner":"a","remaining":2,"capacity":3,"sides":6}}}});
        let s = reserve(&t, &q).unwrap();
        assert_eq!(s["attack"]["used"], 2);
        assert_eq!(s["pools"]["p"]["remaining"], 1);
        assert_eq!(q["ledger"]["pools"]["p"]["remaining"], 2);
        for (path, bad) in [
            ("/actors/a/class_level", json!(2)),
            ("/ledger/pools/p/owner", json!("b")),
            ("/ledger/pools/p/remaining", json!(0)),
            ("/ledger/attack/used", json!(2)),
            ("/ledger/attack/active", json!(false)),
            ("/index", json!(0)),
        ] {
            let mut x = q.clone();
            *x.pointer_mut(path).unwrap() = bad;
            assert!(reserve(&t, &x).is_err());
        }
    }
}
