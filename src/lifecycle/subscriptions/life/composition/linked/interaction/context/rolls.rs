use super::*;

fn evaluate(
    sources: &Sources,
    who: &str,
    test: &str,
    target: Option<&str>,
    roll: &Value,
    skill: &Value,
) -> Result<Value> {
    let ability = key(&roll["ability"])?;
    check(matches!(
        ability,
        "Strength" | "Dexterity" | "Constitution" | "Intelligence" | "Wisdom" | "Charisma"
    ))?;
    let mut adv = false;
    let mut bonus = 0i64;
    let mut replace = None;
    for rule in terms(sources, who) {
        if rule.get("test").is_some() && rule["test"] != "any" && rule["test"] != test {
            continue;
        }
        if rule.get("ability").is_some() && rule["ability"] != ability {
            continue;
        }
        match key(&rule["kind"])? {
            "advantage" => adv = true,
            "replace" => replace = Some(num(&rule["face"])?),
            "adjust"
                if match rule["field"].as_str() {
                    Some("dexterity_save") => test == "save" && ability == "Dexterity",
                    Some("perception") => {
                        test == "check" && ability == "Wisdom" && skill == "Perception"
                    }
                    Some("stealth") => {
                        test == "check" && ability == "Dexterity" && skill == "Stealth"
                    }
                    _ => false,
                } =>
            {
                bonus += rule["amount"].as_i64().ok_or(InvalidArtifact)?
            }
            _ => (),
        }
    }
    let dis = target.is_some_and(|other| {
        other != who
            && terms(sources, other).iter().any(|r| {
                r["direction"] == "incoming" && r["kind"] == "disadvantage" && r["test"] == test
            })
    });
    let mut out = contributions::contest(roll, adv, dis, 0)?;
    if roll.get("replace").is_some() && flag(&roll["replace"])? {
        let v = replace.ok_or(InvalidRequest)?;
        bonus += i64::from(v) - i64::from(num(&out["face"])?);
        out["replaced"] = json!(v);
    }
    out["adjustment"] = json!(bonus);
    out["total"] = json!(out["total"].as_i64().ok_or(InvalidRequest)? + bonus);
    Ok(out)
}
pub(super) fn passes(sources: &Sources, s: &Origin, who: &str, row: &Value) -> Result<bool> {
    let roll = &row["save"];
    let result = evaluate(sources, who, "save", None, roll, &Value::Null)?;
    saved(
        &roll["ability"],
        &s.terms["context"]["select"]["save"],
        result["total"].as_i64().ok_or(InvalidRequest)?,
        num(&s.data["dc"])?,
    )
}
pub(in super::super) fn resolve(
    sources: &Sources,
    actors: &Value,
    who: &str,
    e: &Value,
) -> Result<Value> {
    let test = key(&e["test"])?;
    let target = match test {
        "attack" => {
            let id = key(&e["target"])?;
            check(actors[id].is_object())?;
            Some(id)
        }
        "save" | "check" => None,
        _ => return Err(InvalidRequest),
    };
    if test == "check" {
        key(&e["skill"])?;
    }
    let mut roll = e["roll"].clone();
    if target.is_some() && enclosure::disadvantage(sources, e, actors, who)? {
        flag(&roll["disadvantage"])?;
        roll["disadvantage"] = json!(true);
    }
    evaluate(sources, who, test, target, &roll, &e["skill"])
}
