//! One observed path per applicable origin. Membership, crossing and
//! movement intent are independent facts. No coordinates are inferred.
use super::*;

pub(super) fn bind(s: &mut Origin, input: &Value, actors: &Value, base: u32) -> Result<()> {
    let Some(r) = s.terms.get("enclosure") else {
        return Ok(());
    };
    let at = &input["placement"];
    let extra = s.level.checked_sub(base).ok_or(InvalidRequest)?;
    check(num(&at["distance"])? <= num(&r["range"])?)?;
    let mut data = json!({"geometry":r["shape"],"distance":at["distance"]});
    if r["save"].is_string() {
        let dc = if input.get("grant").is_some() {
            num(&input["grant"]["dc"])?
        } else {
            num(&input["dc"])?
        };
        check(dc > 0)?;
        data["dc"] = json!(dc);
    }
    if r["ground"] == true {
        check(at["ground"] == true && at["visible"] == true)?;
        data["height"] = r["height"].clone();
        data["radius"] = r["radius"].clone();
        data["runes"] = r["runes"].clone();
    }
    for (field, allowed) in [("types", &r["types"]), ("options", &r["filters"])] {
        if allowed.is_null() {
            continue;
        }
        let mut values = Set::new();
        for x in list(&at[field])? {
            let k = key(x)?;
            check(
                values.insert(k)
                    && (allowed.get(k).is_some()
                        || allowed.as_array().is_some_and(|a| a.contains(x))),
            )?;
        }
        check(
            !values.is_empty()
                && (field != "types" || values.len() >= num(&r["minimum_types"])? as usize),
        )?;
        data[field] = json!(values);
    }
    if r["reversible"] == true {
        data["reverse"] = json!(flag(&at["reverse"])?);
    }
    if let Some(unit) = r.get("rounds_per_slot") {
        s.expiry = s
            .expiry
            .checked_add(num(unit)?.checked_mul(extra).ok_or(InvalidRequest)?)
            .ok_or(InvalidRequest)?;
    }
    if let Some(v) = r.get("maximum") {
        let cap = num(v)?
            .checked_add(
                num(&r["growth"])?
                    .checked_mul(extra)
                    .ok_or(InvalidRequest)?,
            )
            .ok_or(InvalidRequest)?;
        check((num(&r["minimum"])?..=cap).contains(&num(&at["side"])?))?;
        data["side"] = at["side"].clone();
    }
    if let Some(n) = r.get("daily") {
        // Host attests consecutive days ending with this application.
        let days = num(&at["consecutive_days"])?;
        check(days > 0 && (days == 1 || at["same_site"] == true))?;
        s.permanent = days >= num(n)?;
        data["days"] = json!(days);
    }
    if r["confine"] == true {
        let shape = key(&at["form"])?;
        check(
            (1..=num(&r["forms"][shape])?).contains(&num(&at["side"])?) && at["complete"] == true,
        )?;
        data["form"] = json!(shape);
        data["side"] = at["side"].clone();
        data["immobile"] = r["immobile"].clone();
        data["invisible"] = r["invisible"].clone();
        if r["solid"] != shape {
            data["bar_half_inches"] = r["bars"].clone();
            data["spacing_half_inches"] = r["spacing"].clone();
        }
        let mut positions = BTreeMap::new();
        for x in list(&at["occupants"])? {
            let who = key(&x["actor"])?;
            let state = match key(&x["fit"])? {
                "full" => "trapped",
                "partial" | "oversize" => "push_outward",
                _ => return Err(InvalidRequest),
            };
            check(actors[who].is_object() && positions.insert(who, state).is_none())?;
        }
        data["placement"] = json!(positions);
    }
    s.data = data;
    Ok(())
}
fn route(s: &Origin, e: &Value) -> Result<(bool, bool, bool)> {
    let p = &e["paths"][s.id];
    let (from, to, crosses) = (flag(&p["from"])?, flag(&p["to"])?, flag(&p["crosses"])?);
    check(crosses || from == to)?;
    Ok((from, to, crosses))
}
fn selected(s: &Origin, actors: &Value, who: &str) -> Result<bool> {
    if actors[who]["actor"]["scope"] == "object" {
        return Ok(false);
    }
    key(&actors[who]["type"])?;
    Ok(list(&s.data["types"])?.contains(&actors[who]["type"]))
}
pub(super) fn disadvantage(
    sources: &Sources,
    e: &Value,
    actors: &Value,
    who: &str,
) -> Result<bool> {
    let mut dis = false;
    for s in sources
        .values()
        .filter(|s| s.effective() && s.terms["enclosure"]["attack"] == "disadvantage")
    {
        if selected(s, actors, who)? {
            dis |= route(s, e)?.1 != flag(&s.data["reverse"])?;
        }
    }
    Ok(dis)
}
fn filters(s: &Origin, e: &Value, actors: &Value, ch: &str) -> Result<bool> {
    let r = &s.terms["enclosure"];
    for opt in list(&s.data["options"])? {
        for pair in list(&r["filters"][key(opt)?])? {
            if pair[0] != ch {
                continue;
            }
            if matches!(ch, "sensor" | "targeting") && key(&e["school"])? != r["school"] {
                continue;
            }
            if ch == "targeting" {
                let who = key(&e["subject"])?;
                check(actors[who].is_object())?;
                if actors[who]["actor"]["scope"] == "object" {
                    continue;
                }
            }
            let (from, to, crosses) = route(s, e)?;
            if match key(&pair[1])? {
                "crossing" => crosses,
                "different_sides" => from != to,
                "inside" => to,
                "inside_or_crossing" => to || crosses,
                "either_side_inside" => from || to,
                _ => return Err(InvalidArtifact),
            } {
                return Ok(true);
            }
        }
    }
    Ok(false)
}
pub(super) fn blocks(
    sources: &Sources,
    s: &Origin,
    e: &Value,
    actors: &Value,
    ch: &str,
) -> Result<bool> {
    let r = &s.terms["enclosure"];
    if !s.effective() || !r.is_object() {
        return Ok(false);
    }
    if r["filters"].is_object() && filters(s, e, actors, ch)? {
        return Ok(true);
    }
    if r["ethereal"] == true && ch == "ethereal" {
        return Ok(route(s, e)?.2);
    }
    if r["solid"].is_string()
        && s.data["form"] == r["solid"]
        && matches!(
            ch,
            "physical" | "casting" | "effect" | "reach" | "matter" | "targeting"
        )
    {
        return Ok(route(s, e)?.2);
    }
    let protection = r["protect"]
        .as_array()
        .is_some_and(|a| a.iter().any(|x| x == ch));
    if !protection && !matches!(ch, "physical" | "teleport" | "planar") {
        return Ok(false);
    }
    if r["save"].is_null() {
        return Ok(false);
    }
    let who = key(&e["subject"])?;
    let reverse = s.data["reverse"] == true;
    if r["types"].is_array() && !selected(s, actors, who)? {
        return Ok(false);
    }
    let (from, to, crosses) = route(s, e)?;
    if protection {
        return Ok(to != reverse);
    }
    let confine = r["confine"] == true;
    let entering = !(reverse || confine);
    let magical = ch != "physical";
    if !crosses
        || (magical && (from == to || to != entering))
        || (!magical && from != to && to != entering)
    {
        return Ok(false);
    }
    if confine && !from {
        return Ok(false);
    }
    if !magical {
        if e["magical"] == true {
            return Ok(false);
        }
        return Ok(r["willing_only"] != true || flag(&e["willing"])?);
    }
    check(list(&r["methods"])?.contains(&json!(ch)) && actors[who].is_object())?;
    let roll = &e["paths"][s.id]["save"];
    let v = context::resolve(sources, actors, who, &json!({"test":"save","roll":roll}))?;
    Ok(!saved(
        &roll["ability"],
        &r["save"],
        v["total"].as_i64().ok_or(InvalidRequest)?,
        num(&s.data["dc"])?,
    )?)
}
pub(super) fn dispel(s: &mut Origin, e: &Value) -> Result<Value> {
    check(s.effective() && s.terms["enclosure"].is_object() && flag(&e["confirmed"])?)?;
    if s.terms["enclosure"]["dispel"] != false {
        s.live = false;
    }
    Ok(json!({"active":s.live}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_passage_is_qualified_per_origin() {
        let t = json!({"enclosure":{"range":10,"shape":"cylinder","types":["Fey"],"minimum_types":1,"reversible":true,"save":"Charisma","methods":["teleport"]}});
        let p = json!({"level":1,"held":[],"ports":{"subscriptions":t}});
        let a = json!({"a":{"type":"Fey"}});
        let x = json!({"cast":"left","caster":"a","slot":1,"dc":14,"placement":{"distance":9,"types":["Fey"],"reverse":false}});
        let mut y = x.clone();
        y["cast"] = json!("right");
        y["dc"] = json!(15);
        let sources = Sources::from([
            ("left", super::super::bind(&p, &x, 10, &a).unwrap()),
            ("right", super::super::bind(&p, &y, 10, &a).unwrap()),
        ]);
        let path = json!({"from":false,"to":true,"crosses":true,"save":{"ability":"Charisma","faces":[14],"advantage":false,"disadvantage":false,"modifier":0}});
        let mut e = json!({"subject":"a","paths":{"left":path,"right":path}});
        assert_eq!(
            boundary::denied(&sources, &e, &a, "teleport", None).unwrap(),
            vec!["right"]
        );
        e["paths"]["left"]["save"] = Value::Null;
        assert!(boundary::denied(&sources, &e, &a, "teleport", None).is_err());
    }
}
