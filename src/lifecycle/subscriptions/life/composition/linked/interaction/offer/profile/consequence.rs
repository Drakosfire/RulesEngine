//! The target supplies observations, never the grant or its threshold.
//! Retain the installed action key on the recipient for later uses.
use super::*;

fn terms(rule: &Value) -> Result<&Value> {
    exact(rule, &["when", "grant"])?;
    let gate = &rule["when"];
    exact(gate, &["property", "domain", "accept"])?;
    key(&gate["property"])?;
    let domain = list(&gate["domain"])?;
    let prefix = list(&gate["accept"])?;
    check(domain.len() > 1 && !prefix.is_empty() && domain.starts_with(prefix))?;
    for (i, name) in domain.iter().enumerate() {
        check(key(name)?.trim() == name && !domain[..i].contains(name))?;
    }
    let g = &rule["grant"];
    exact(g, &["label", "until", "near", "stand", "crawl"])?;
    key(&g["label"])?;
    check(
        g["until"] == "stand"
            && num(&g["near"])? > 0
            && num(&g["stand"])? > 0
            && num(&g["crawl"])? > 0,
    )?;
    Ok(g)
}

pub(super) fn applies<'a>(rule: &'a Value, target: &Value) -> Result<Option<&'a Value>> {
    let g = terms(rule)?;
    let when = &rule["when"];
    let fact = &target["properties"][key(&when["property"])?];
    let domain = list(&when["domain"])?;
    let accepted = list(&when["accept"])?;
    let immune = flag(&target["immunities"][key(&g["label"])?])?;
    // All printed alternatives must lead to the same consequence. An
    // unresolved choice must never be silently replaced with its first value.
    let values = fact
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_else(|| std::slice::from_ref(fact));
    check(!values.is_empty() && values.len() <= domain.len())?;
    let applies = !immune && accepted.contains(&values[0]);
    for (index, v) in values.iter().enumerate() {
        check(
            domain.contains(v)
                && !values[..index].contains(v)
                && applies == (!immune && accepted.contains(v)),
        )?;
    }
    Ok(applies.then_some(g))
}

pub(in crate::lifecycle::subscriptions::life::composition) fn posture<'a>(
    actor: &Value,
    programs: &'a Value,
) -> Result<Option<&'a Value>> {
    let Some(source) = actor.get("posture") else {
        return Ok(None);
    };
    let action = &programs[key(source)?];
    check(action["held"] == json!([]) && action["schema"] == "h4.action/1")?;
    terms(&action["ports"]["offer"]["profile"]["on_hit"]).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordered_observations_require_both_facts_and_the_installed_definition() {
        let rule = json!({"when":{"property":"stability","domain":["low","high"],"accept":["low"]},
            "grant":{"label":"Off balance","until":"stand","near":2,"crawl":1,"stand":3}});
        let mut actor =
            json!({"properties":{"stability":"low"},"immunities":{"Off balance":false}});
        assert_eq!(applies(&rule, &actor).unwrap(), Some(&rule["grant"]));
        actor["properties"]["stability"] = json!("high");
        assert!(applies(&rule, &actor).unwrap().is_none());
        let mut broader = rule.clone();
        broader["when"]["domain"] = json!(["low", "mid", "high"]);
        broader["when"]["accept"] = json!(["low", "mid"]);
        for values in [json!(["low", "mid"]), json!(["mid", "low"])] {
            actor["properties"]["stability"] = values;
            assert!(applies(&broader, &actor).unwrap().is_some());
        }
        for values in [
            json!([]),
            json!(["mid", "high"]),
            json!(["mid", "mid"]),
            json!(["other"]),
        ] {
            actor["properties"]["stability"] = values;
            assert!(applies(&broader, &actor).is_err());
        }
        actor["properties"]["stability"] = json!("low");
        actor["immunities"] = json!({});
        assert!(applies(&rule, &actor).is_err());
        actor["posture"] = json!("unbound");
        assert!(posture(&actor, &json!({})).is_err());
        for (path, value) in [
            ("/when/accept", json!(["high"])),
            ("/when/accept", json!([])),
            ("/when/domain", json!(["low", "low"])),
            ("/grant/near", json!(0)),
            ("/grant/stand", json!(0)),
            ("/grant/until", json!("forever")),
            ("/grant/crawl", json!(-1)),
            ("/grant/label", json!(" ")),
        ] {
            let mut bad = rule.clone();
            *bad.pointer_mut(path).unwrap() = value;
            assert!(terms(&bad).is_err());
        }
    }
}
