//! Compose constraints before proposing a choice. No lexical source wins.
use super::*;

fn random(t: &Value, e: &Value) -> Result<Value> {
    let face = num(&e["behavior"])?;
    let mut result = json!({"blocked":t["blocked"]});
    for row in list(&t["rows"])? {
        if !(num(&row["min"])?..=num(&row["max"])?).contains(&face) {
            continue;
        }
        result["behavior"] = row["behavior"].clone();
        match key(&row["behavior"])? {
            "all_movement_random_direction" => {
                let i = num(&e["direction_die"])?
                    .checked_sub(1)
                    .ok_or(InvalidRequest)?;
                result["direction"] = list(&t["directions"])?
                    .get(i as usize)
                    .ok_or(InvalidRequest)?
                    .clone();
                result["action"] = json!(false);
            }
            "no_move_no_action" => {
                result["moves"] = json!(false);
                result["action"] = json!(false);
            }
            "no_move_random_melee_if_available" => {
                let targets = list(&e["within_reach"])?;
                result["moves"] = json!(false);
                if targets.is_empty() {
                    result["action"] = json!(false);
                } else {
                    let at = num(&e["random_index"])? as usize;
                    let who = key(targets.get(at).ok_or(InvalidRequest)?)?;
                    check(e["actor"] != who)?;
                    result["melee"] = json!(who);
                }
            }
            "target_chooses" => (),
            _ => return Err(InvalidArtifact),
        }
        return Ok(result);
    }
    Err(InvalidRequest)
}

fn route(sources: &Sources, actors: &Value, e: &Value, who: &str, rule: &Value) -> Result<Value> {
    let step = &e["route"];
    let speed = num(&step["speed"])?;
    let mode = key(&step["mode"])?;
    let limit = if mode == "walk" {
        speed
    } else {
        movement::mode_speed(sources, who, mode, speed)?
    };
    let allowed =
        limit > 0 && flag(&step["available"])? && movement::legal(sources, step, actors, who)?;
    if !allowed {
        return Ok(json!({"possible":false}));
    }
    let distance = num(&step["feet"])?;
    check(distance <= limit && step["qualifies"] == true)?;
    let end = if let Some(max) = rule.get("ends_turn_if_moves_within_feet") {
        num(&step["distance_after"])? <= num(max)?
    } else {
        rule["movement"] == "away_fastest_available"
    };
    Ok(json!({"possible":true,"feet":distance,"ends_turn":end}))
}

pub(in super::super) fn decide(sources: &mut Sources, e: &Value, actors: &Value) -> Result<Value> {
    let who = key(&e["actor"])?;
    check(actors[who].is_object() && sources[key(&e["source"])?].terms["constraint"].is_object())?;
    let decision = e["kind"] == "decide";
    if decision {
        check(e["owner"] == who)?;
    }
    let mut blocks = Vec::new();
    let mut social = Vec::new();
    let mut orders = BTreeMap::new();
    let mut rolls = Vec::new();
    let mut guidance = BTreeMap::new();
    for s in sources.values().filter(|s| subject(s, who)) {
        let r = &s.terms["constraint"];
        let row = &s.data["subjects"][who];
        if r["restrictions"].is_object() {
            if !decision
                && e["target"] == s.caster
                && matches!(key(&e["method"])?, "attack" | "damage" | "magic")
            {
                blocks.push(s.id.to_owned());
            }
            social.push(s.caster.to_owned());
        }
        if !decision {
            continue;
        }
        if let Some(t) = r.get("table") {
            check(row["rolled"] != e["turn"] && row["rolled"].is_null())?;
            orders.insert(s.id.to_owned(), random(t, &e["rolls"][s.id])?);
            rolls.push(s.id.to_owned());
        }
        if r["next_turn"].is_object() {
            if row["due"] != e["turn"] {
                continue;
            }
            orders.insert(s.id.to_owned(), s.data["directive"].clone());
        }
        if r["words"].is_number() {
            orders.insert(s.id.to_owned(), json!({"pursue":s.data["course"]}));
        }
        if r["penalty"].is_object() {
            guidance.insert(s.id.to_owned(), json!({"risk":s.data["course"]}));
        }
        if r["authority"].is_object() {
            if row["order"].is_string() {
                orders.insert(s.id.to_owned(), json!({"obey":row["order"]}));
            } else {
                guidance.insert(s.id.to_owned(), r["authority"]["idle_focus"].clone());
            }
        }
        if row["direction"].is_string() && row["due"] == e["turn"] {
            orders.insert(
                s.id.to_owned(),
                json!({"direction":row["direction"],"route":"safest","maximum":true}),
            );
        }
    }
    if !decision {
        return Ok(
            json!({"allowed":blocks.is_empty(),"blocked_by":blocks,"social_advantage":social}),
        );
    }
    let mut result = json!({"free":orders.is_empty(),"guidance":guidance,"orders":orders,"social_advantage":social});
    if orders.values().any(|x| Some(x) != orders.values().next()) {
        // A choice of authority must be explicit. Keep the other sources live.
        let Some(ruling) = e.get("ruling") else {
            return Ok(json!({"decision":"host_required","orders":orders}));
        };
        let select = key(&ruling["source"])?;
        key(&ruling["reason"])?;
        check(orders.contains_key(select))?;
        result["selected"] = json!(select);
        orders.retain(|id, _| id == select);
    } else {
        check(e.get("ruling").is_none())?;
    }
    for rule in orders.values() {
        if rule["route"].is_string() || rule["movement"].is_string() {
            result["move"] = route(sources, actors, e, who, rule)?;
        }
    }
    for id in rolls {
        sources.get_mut(id.as_str()).ok_or(InvalidRequest)?.data["subjects"][who]["turn_rule"] =
            result["orders"][&id].clone();
        sources.get_mut(id.as_str()).ok_or(InvalidRequest)?.data["subjects"][who]["rolled"] =
            e["turn"].clone();
    }
    Ok(result)
}
