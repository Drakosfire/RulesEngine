//! Authorize a bounded projection. Only disclosure values cross into the observer answer.
use super::*;
pub(super) type Spent = Set<(String, u32, String)>;
pub(super) fn pay(e: &Value, who: &str, cost: &Value, spent: &mut Spent) -> Result<()> {
    check(
        e["owner"] == who
            && e["actor"] == who
            && e["action"] == *cost
            && e["available"] == true
            && e["can_act"] == true
            && spent.insert((who.to_owned(), num(&e["turn"])?, key(cost)?.to_owned())),
    )
}

pub(super) fn bind(s: &mut Origin, input: &Value, actors: &Value) -> Result<()> {
    if let Some(p) = s.terms.get("protection") {
        let t = &input["protected"];
        let id = key(&t["id"])?;
        check(t["touch"] == true)?;
        if t["kind"] == "creature" {
            check(actors[id].is_object() && t["willing"] == true)?;
        } else {
            check(
                list(&p["kinds"])?.contains(&t["kind"])
                    && num(&t["largest_feet"])? <= num(&p["maximum"])?,
            )?;
        }
        s.data = json!({"protected":id});
    }
    if let Some(rule) = s.terms.get("query") {
        if rule["nearest"] == true {
            let want = &input["seek"];
            let specific = want.get("id").is_some();
            check(specific != want.get("kind").is_some())?;
            key(if specific { &want["id"] } else { &want["kind"] })?;
            if rule["lead"] == true {
                check(want["familiar"] == true)?;
                if specific || flag(&rule["kind_sighting"])? {
                    check(num(&want["seen_feet"])? <= num(&rule["sighting"])?)?;
                }
            } else {
                check(!specific)?;
            }
            s.data["seek"] = want.clone();
        }
        if rule["sensor"] == true {
            check(num(&input["origin"]["feet"])? <= num(&rule["placement"])?)?;
            s.data = json!({"origin":key(&input["origin"]["site"])?,"traits":rule["traits"],"darkvision":rule["vision"]});
        }
    }
    Ok(())
}

pub(super) fn relocate(sources: &mut Sources, e: &Value, spent: &mut Spent) -> Result<Value> {
    let id = key(&e["source"])?;
    let s = &sources[id];
    let r = &s.terms["query"];
    check(
        s.effective()
            && r["sensor"] == true
            && e["from"] == s.data["origin"]
            && num(&e["feet"])? <= num(&r["movement"])?,
    )?;
    pay(e, s.caster, &r["cost"], spent)?;
    let clear = !flag(&e["solid"])? || num(&e["opening_inches"])? >= num(&r["opening"])?;
    if clear && boundary::denied(sources, e, &Value::Null, "sensor", None)?.is_empty() {
        sources.get_mut(id).ok_or(InvalidRequest)?.data["origin"] = json!(key(&e["to"])?);
    }
    Ok(json!({"origin":sources[id].data["origin"]}))
}

pub(super) fn obstructed(rule: &Value, item: &Value) -> Result<bool> {
    if rule.get("forms").is_none() && rule["lead"] != true {
        return Ok(false);
    }
    for layer in list(&item["layers"])? {
        let kind = key(&layer["material"])?;
        if rule["lead"] == true {
            if kind == "lead" || kind == "thin_lead_sheet" {
                return Ok(true);
            }
        } else if list(&rule["forms"])?.contains(&layer["material"]) || kind == "lead" {
            return Ok(true);
        } else if let Some(limit) = rule["thickness"].get(kind) {
            let inches = layer["inches"].as_f64().ok_or(InvalidRequest)?;
            check(inches >= 0.0)?;
            if inches >= f64::from(num(limit)?) {
                return Ok(true);
            }
        } else {
            check(kind == "other")?;
        }
    }
    Ok(false)
}

fn entitled(sources: &Sources, s: &Origin, item: &Value, actors: &Value) -> Result<bool> {
    let q = &s.terms["query"];
    for other in sources.values().filter(|o| o.effective()) {
        if let Some(block) = other.terms.get("protection") {
            if other.data["protected"] == item["id"]
                && (block["school"] == q["school"]
                    || q["sensor"] == true && block["sensor"] == true)
            {
                return Ok(false);
            }
        }
    }
    Ok(!obstructed(q, item)?
        && boundary::denied(sources, item, actors, "detection", Some(s.level))?.is_empty())
}

fn visible(sources: &Sources, s: &Origin, item: &Value, actors: &Value) -> Result<bool> {
    if !flag(&item["line_of_sight"])?
        || !boundary::denied(sources, item, actors, "sight", None)?.is_empty()
    {
        return Ok(false);
    }
    let q = &s.terms["query"];
    let reveal = q.get("ethereal").is_some()
        || sources.values().any(|o| {
            o.effective() && o.caster == s.caster && o.terms["query"].get("ethereal").is_some()
        });
    if flag(&item["invisible"])? && !reveal && !flag(&item["invisible_suppressed"])? {
        return Ok(false);
    }
    Ok(flag(&item["lit"])? || q["sensor"] == true && num(&item["feet"])? <= num(&q["vision"])?)
}

fn nearest(s: &Origin, eligible: Vec<&Value>) -> Result<Value> {
    let r = &s.terms["query"];
    let seek = &s.data["seek"];
    let mut candidates = vec![];
    for item in eligible {
        if !list(&r["subjects"])?.contains(&item["category"]) {
            continue;
        }
        if seek.get("id").is_some() {
            if seek["id"] != item["id"] {
                continue;
            }
        } else if key(&item["kind"])? != key(&seek["kind"])? {
            continue;
        }
        if r["changed"] == true && flag(&item["changed_form"])? {
            continue;
        }
        candidates.push((num(&item["feet"])?, item));
    }
    candidates.sort_by_key(|p| p.0);
    let Some((feet, item)) = candidates.first() else {
        return Ok(Value::Null);
    };
    check(candidates.get(1).is_none_or(|p| p.0 != *feet))?;
    let mut answer = json!({"direction":key(&item["direction"])?});
    for field in list(&r["fields"])? {
        match key(field)? {
            "direction" => {}
            "distance" => answer["distance"] = json!(feet),
            "motion" => {
                if flag(&item["moving"])? {
                    answer["motion"] = json!(key(&item["motion"])?);
                }
            }
            _ => return Err(InvalidArtifact),
        }
    }
    Ok(answer)
}

pub(super) fn resolve(
    sources: &Sources,
    e: &Value,
    actors: &Value,
    spent: &mut Spent,
) -> Result<Value> {
    let s = &sources[key(&e["source"])?];
    let r = &s.terms["query"];
    check(r.is_object() && s.effective() && e["actor"] == s.caster && e["complete"] == true)?;
    let inspect = e["kind"] == "inspect";
    if inspect {
        pay(e, s.caster, &r["inspection"], spent)?;
    }
    if r["sensor"] == true {
        check(e["site"] == s.data["origin"])?;
    }
    let mut seen = Set::new();
    let mut eligible = Vec::new();
    let mut sensed = false;
    let observations = list(&e["observations"])?
        .iter()
        .map(|item| appearance::reported(sources, item, r, s.caster))
        .collect::<Result<Vec<_>>>()?;
    for item in &observations {
        check(seen.insert(key(&item["id"])?))?;
        if let Some(radius) = r.get("radius") {
            if num(&item["feet"])? > num(radius)? {
                continue;
            }
        }
        if !entitled(sources, s, item, actors)? {
            continue;
        }
        if let Some(prop) = r.get("property") {
            if !flag(&item[key(prop)?])? {
                continue;
            }
        }
        if let Some(types) = r.get("categories") {
            key(&item["category"])?;
            if !list(types)?.contains(&item["category"]) {
                continue;
            }
        }
        sensed = true;
        let needs_sight =
            r["sight"] == true || r["sensor"] == true || r.get("ethereal").is_some() || inspect;
        if needs_sight && !visible(sources, s, item, actors)? {
            continue;
        }
        eligible.push(item);
    }
    if inspect {
        check(sensed)?;
    }
    let mut disclosure = vec![];
    if r["nearest"] == true {
        return Ok(json!({"answer":nearest(s,eligible)?}));
    }
    if r["property"] == "magical" && !inspect {
        return Ok(json!({"answer":{"presence":!eligible.is_empty()}}));
    }
    for item in eligible {
        if inspect {
            key(&item["category"])?;
            if list(&r["bearers"])?.contains(&item["category"]) {
                let mut aura = json!({"aura":item["id"]});
                if flag(&item["spell"])? {
                    aura["school"] = json!(key(&item["school"])?);
                }
                disclosure.push(aura);
            }
        } else if r["sensor"] == true || r.get("ethereal").is_some() {
            let mut appearance = json!({"appearance":key(&item["appearance"])?});
            if let Some(types) = r.get("subjects") {
                if !list(types)?.contains(&item["category"]) {
                    continue;
                }
                if flag(&item["ethereal"])? {
                    appearance["aspect"] = r["ethereal"].clone();
                }
            }
            disclosure.push(appearance);
        } else if r["sight"] == true {
            let danger = json!(key(&item["general_danger"])?);
            if !disclosure.contains(&danger) {
                disclosure.push(danger);
            }
        } else {
            let mut entry = json!({});
            for field in list(&r["fields"])? {
                let name = key(field)?;
                entry[name] = json!(key(&item[name])?);
            }
            disclosure.push(entry);
        }
    }
    if r["sight"] == true {
        return Ok(
            json!({"answer":{"presence":!disclosure.is_empty(),"general_danger":disclosure}}),
        );
    }
    Ok(json!({"answer":disclosure}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sheet_and_thickness_are_distinct() {
        let r = json!({"forms":["thin_lead_sheet"],"thickness":{"metal":1}});
        let sample = |n: f64| json!({"layers":[{"material":"metal","inches":n}]});
        assert!(!obstructed(&r, &sample(0.5)).unwrap());
        assert!(obstructed(&r, &sample(1.0)).unwrap());
        assert!(obstructed(&r, &sample(-1.0)).is_err());
        assert!(obstructed(&r, &json!({"layers":[{"material":"thin_lead_sheet"}]})).unwrap());
        assert!(obstructed(&r, &json!({})).is_err());
    }
}
