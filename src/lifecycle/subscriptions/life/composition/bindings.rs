//! Materialize arguments for existing actor-aware solvers. The H5 transport
//! carries proof and program pins. No operation or argument is read from it.
use super::*;

fn copy(to: &mut Value, from: &Value, names: &str) {
    for k in names.split_whitespace() {
        if let Some(v) = from.get(k) {
            to[k] = v.clone();
        }
    }
}

fn attack(p: &Value, a: &Value) -> Result<Value> {
    actions::fields(
        a,
        &["entry", "pool", "roll", "next", "on_hit", "miss", "delayed"],
    )?;
    let e = &a["entry"];
    let d = &a["pool"];
    let mut spec = json!({"op":"attack","dice":d["count"]});
    copy(&mut spec, p, "level price");
    if !p["turn_limit"].is_null() {
        spec["limit"] = p["turn_limit"].clone();
    }
    copy(&mut spec, e, "natural critical count");
    match key(&e["kind"])? {
        "melee" => spec["delivery"] = json!("melee"),
        "ranged" => {}
        _ => return Err(InvalidArtifact),
    }
    copy(&mut spec, d, "kind sides");
    let (basis, term) = match (e.get("growth"), d.get("growth")) {
        (Some(g), None) => ("count", g),
        (None, Some(g)) => ("dice", g),
        _ => return Err(InvalidArtifact),
    };
    spec["growth"] = term.clone();
    spec["scale"] = json!(basis);
    copy(
        &mut spec,
        &a["roll"],
        "modes opposed signed minimum ability feature source",
    );
    copy(&mut spec, a, "miss delayed on_hit");
    if let Some(next) = a.get("next") {
        check(spec.get("on_hit").is_none())?;
        spec["on_hit"] = next.clone();
    }
    Ok(spec)
}

fn damage(s: &Value) -> Result<Value> {
    let e = &s["entry"];
    let d = &s["pool"];
    let mut spec = json!({"op":"save_damage","resolution":"saving_throw",
        "ability":key(&e["ability"])?.to_ascii_lowercase(),"base":d["count"],
        "damage_type":d["kind"]});
    copy(&mut spec, d, "growth sides mixed pools");
    copy(
        &mut spec,
        e,
        "scope direct selection visible perception type_save alternative",
    );
    copy(
        &mut spec,
        s,
        "delayed area_effect consequences object_damage on_death terrain",
    );
    if let Some(term) = s.get("next") {
        spec["on_failure"] = term.clone();
    }
    spec["success"] = if d["divisor"].is_null() {
        json!({"kind":"none"})
    } else {
        json!({"kind":"floor","divisor":d["divisor"]})
    };
    Ok(spec)
}

fn factory(p: &Value, b: &Value) -> Result<Value> {
    // The released solvers have narrower signatures than the graph.
    // Refuse a consumer the selected solver would silently discard.
    let kinds: &[&str] = if b.get("stages").is_some() {
        &[
            "entry",
            "stages",
            "initial",
            "implies",
            "maintenance",
            "stops",
        ]
    } else if b.get("pool").is_some() {
        &[
            "entry",
            "pool",
            "delayed",
            "next",
            "area_effect",
            "consequences",
            "object_damage",
            "on_death",
            "terrain",
        ]
    } else if b.get("remove").is_some() || b.get("restore").is_some() {
        &["remove", "restore"]
    } else if b.get("temporary").is_some() {
        &["temporary"]
    } else if b.get("derive").is_some() {
        &["derive", "ranking"]
    } else if b.get("roll").is_some() {
        &["entry", "roll"]
    } else {
        &["entry", "grant", "retry", "ranking"]
    };
    actions::fields(b, kinds)?;
    let mut arg = json!({});
    copy(&mut arg, p, "level price turn_limit concentration");
    copy(&mut arg,&p["selection"],"target range range_feet visible radius radius_feet maximum_targets shape extent width maximum_cubes requires_willing creature_type cone_feet");
    let e = &b["entry"];
    if b.get("stages").is_some() {
        arg["op"] = json!("lifecycle");
        copy(&mut arg, e, "ability exceptions");
        return Ok(arg);
    }
    if b.get("pool").is_some() {
        arg["damage"] = damage(b)?;
        arg["op"] = json!("save_damage");
        arg["ability"] = arg["damage"]["ability"].clone();
        return Ok(arg);
    }
    copy(&mut arg, p, "casting_time components material");
    copy(
        &mut arg,
        &p["capacity"],
        "base_targets extra_targets_per_slot",
    );
    copy(&mut arg, &p["duration"], "rounds seconds");
    copy(&mut arg, &p["casting"], "caster ability");
    copy(&mut arg, b, "ranking retry");
    copy(
        &mut arg,
        &b["restore"],
        "base sides growth flat increment policy restore_temporary modifiers",
    );
    let grant = &b["grant"];
    let op = if b.get("remove").is_some() {
        arg["removal"] = b["remove"].clone();
        "end_conditions"
    } else if b.get("restore").is_some() {
        "restore_hp"
    } else if let Some(term) = b.get("temporary") {
        copy(&mut arg, term, "base sides flat extra_per_slot policy");
        "grant_temporary_hp"
    } else if let Some(modifier) = b.get("derive") {
        arg["modifier"] = modifier.clone();
        "derived_ac"
    } else if let Some(roll) = b.get("roll") {
        copy(&mut arg, roll, "rolls signed_die");
        arg["save"] = e["ability"].clone();
        "grant_roll_die"
    } else if b.get("retry").is_some() {
        arg["save"] = e["ability"].clone();
        arg["on_failure"] = grant["definition"].clone();
        "recurring_save"
    } else if grant.get("definition").is_some() {
        let d = &grant["definition"];
        let mut change = json!({"opposed_mode":grant["opposed_mode"],
            "cannot_see":d["lost"]=="sight",
            "automatic_failure":format!("ability_checks_requiring_{}",key(&d["fails_checks_requiring"])?),
            "until":grant["clock"]["until"]});
        copy(&mut change, d, "name attack_roll_modifiers");
        arg["ability"] = e["ability"].clone();
        arg["on_failure"] = change;
        "save_condition"
    } else if grant.get("kind").is_some() {
        arg["change"] = grant.clone();
        "timed_touch"
    } else {
        return Err(InvalidArtifact);
    };
    arg["op"] = json!(op);
    Ok(arg)
}

pub(super) fn project(programs: &Value) -> Result<Value> {
    let mut result = json!({});
    for (id, p) in programs.as_object().ok_or(InvalidArtifact)? {
        check(p["schema"] == "h4.action/1" && list(&p["held"])?.is_empty())?;
        let ports = &p["ports"];
        // Select actor-aware contracts by their requirements. No inventory,
        // identifier, or transport from the published bundle is an input.
        if !p["selection"].is_object() && !ports["attack"]["roll"].is_object() {
            continue;
        }
        check(ports.as_object().is_some_and(|m| m.len() == 1))?;
        let arg = match (
            ports.get("attack"),
            ports.get("save"),
            ports.get("automatic"),
        ) {
            (Some(a), None, None) if a["roll"].is_object() => attack(p, a)?,
            (None, Some(b), None) | (None, None, Some(b)) if p["selection"].is_object() => {
                factory(p, b)?
            }
            _ => return Err(InvalidArtifact),
        };
        result[id] = arg;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_drop_an_extra_consumer() {
        let p = json!({"x":{"schema":"h4.action/1","held":[],"selection":{},
        "ports":{"automatic":{"restore":{},"derive":{}}}}});
        assert!(project(&p).is_err());
    }
    #[test]
    fn no_implicit_growth_or_partial_release() {
        let mut p = json!({"x":{"schema":"h4.action/1","held":[],"ports":{"attack":{"entry":{"kind":"ranged"},"pool":{},"roll":{}}}}});
        assert!(project(&p).is_err());
        p["x"]["ports"]["attack"]["entry"]["growth"] = json!({"basis":"fixed"});
        p["x"]["held"] = json!(["pending"]);
        assert!(project(&p).is_err());
    }
}
