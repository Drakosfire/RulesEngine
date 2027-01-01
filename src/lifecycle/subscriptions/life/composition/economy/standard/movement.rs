use super::*;

fn speed(a: &Value) -> Result<u32> {
    let current = bounded(&a["speed"])?;
    if a["immobile"] == true {
        return Ok(0);
    }
    Ok(current)
}

pub(super) fn resolve(kind: &str, t: &Value, a: &Value) -> Result<Value> {
    match kind {
        "ward" => {
            check(
                t["movement_provokes_for_rest_of_turn"] == false
                    && t["disengage_window"] == "rest_of_turn",
            )?;
            Ok(term("nonprovoking", "turn_end", Value::Null))
        }
        "extend" => {
            check(
                t["duration"] == "current_turn"
                    && t["extra"] == "adjusted_speed"
                    && t["choice"] == "available_speed",
            )?;
            Ok(term("extra_movement", "turn_end", json!(speed(a)?)))
        }
        "travel" => {
            check(
                t["requires_same_turn"] == true
                    && t["limit"] == "speed"
                    && t["requires_own_turn"] == true,
            )?;
            let base = speed(a)?;
            let used = bounded(&a["used"])?;
            let extra = bounded(&a["extra"])?;
            let feet = bounded(&a["feet"])?;
            let cost = feet
                .checked_add(bounded(&a["surcharge"])?)
                .ok_or(InvalidRequest)?;
            let left = if base == 0 {
                0
            } else {
                (base + extra).saturating_sub(used)
            };
            check(cost <= left && feet > 0)?;
            Ok(json!({"kind":"move","until":"turn_end","value":cost,"left":left-cost}))
        }
        "posture" => {
            let n = speed(a)?;
            check(n > 0 && t["requires_speed"] == true && t["requires_positive_speed"] == true)?;
            if yes(&a["prone"])? {
                let cost = n
                    .checked_div(num(&t["righting_divisor"])?)
                    .ok_or(InvalidArtifact)?;
                check(cost + bounded(&a["used"])? <= n + bounded(&a["extra"])?)?;
                Ok(term("stand", "turn_end", json!(cost)))
            } else {
                check(t["movement_cost"] == 0)?;
                Ok(term("prone", "removed", Value::Null))
            }
        }
        "evade" => {
            check(
                t["ends_at_start_of_next_turn"] == true
                    && t["removed_if_incapacitated"] == true
                    && t["removed_at_speed_zero"] == true
                    && t["incoming"] == "disadvantage"
                    && t["requires_attacker_visible"] == true
                    && t["advantaged_saves"] == json!(["dexterity"]),
            )?;
            if speed(a)? == 0 || yes(&a["incapacitated"])? {
                return Ok(json!({"kind":"expired"}));
            }
            match a.get("test") {
                None => Ok(term("evasion", "next_start", Value::Null)),
                Some(v) if v == "attack" => Ok(
                    json!({"kind":"mode","mode":if yes(&a["visible"])?{"disadvantage"}else{"normal"}}),
                ),
                Some(v) if v == "save" => Ok(
                    json!({"kind":"mode","mode":if list(&t["advantaged_saves"])?.contains(&a["ability"]){"advantage"}else{key(&a["ability"])?;"normal"}}),
                ),
                _ => Err(InvalidRequest),
            }
        }
        "interrupt" => {
            check(
                t["trigger"] == "leaves_reach"
                    && t["timing"] == "immediately_before_leaving"
                    && t["attack_count"] == 1
                    && t["response"] == "respond"
                    && t["requires_visible_creature"] == true
                    && t["teleport_exempt"] == true
                    && t["resume_interrupted_other_turn"] == true,
            )?;
            check(
                yes(&a["leaving"])?
                    && yes(&a["visible"])?
                    && !yes(&a["nonprovoking"])?
                    && !yes(&a["teleport"])?
                    && list(&t["exempt_if_moved_without"])?.contains(&a["cause"])
                    && list(&t["attack_kinds"])?.contains(&a["method"]),
            )?;
            Ok(json!({"kind":"strike_once","method":a["method"],"when":t["timing"]}))
        }
        _ => Err(InvalidRequest),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn split_move_and_lost_speed() {
        let t = json!({"requires_same_turn":true,"requires_own_turn":true,"limit":"speed"});
        let mut a = json!({"speed":30,"extra":30,"used":17,"feet":33,"surcharge":10});
        assert_eq!(resolve("travel", &t, &a).unwrap()["left"], 0);
        for speed in [29, 0] {
            a["speed"] = json!(speed);
            assert!(resolve("travel", &t, &a).is_err());
        }
    }
    #[test]
    fn never_opportunity_on_forced_movement() {
        let t = json!({"trigger":"leaves_reach","timing":"immediately_before_leaving","attack_count":1,
        "response":"respond","requires_visible_creature":true,"teleport_exempt":true,"resume_interrupted_other_turn":true,
        "exempt_if_moved_without":["movement"],"attack_kinds":["melee_weapon"]});
        let a = json!({"leaving":true,"visible":true,"nonprovoking":false,"teleport":false,"cause":"movement","method":"melee_weapon"});
        assert!(resolve("interrupt", &t, &a).is_ok());
        for (k, v) in [
            ("cause", json!("forced")),
            ("method", json!("bow")),
            ("leaving", json!(false)),
            ("visible", json!(false)),
            ("nonprovoking", json!(true)),
            ("teleport", json!(true)),
        ] {
            let mut b = a.clone();
            b[k] = v;
            assert!(resolve("interrupt", &t, &b).is_err());
        }
    }
}

#[test]
fn dodge_ends_and_checks_observer() {
    let t = json!({"ends_at_start_of_next_turn":true,"removed_if_incapacitated":true,
        "removed_at_speed_zero":true,"incoming":"disadvantage","requires_attacker_visible":true,
        "advantaged_saves":["dexterity"]});
    let mut a = json!({"test":"attack","speed":30,"visible":true,"incapacitated":false});
    assert_eq!(resolve("evade", &t, &a).unwrap()["mode"], "disadvantage");
    a["visible"] = json!(false);
    assert_eq!(resolve("evade", &t, &a).unwrap()["mode"], "normal");
    a["test"] = json!("save");
    a["ability"] = json!("dexterity");
    assert_eq!(resolve("evade", &t, &a).unwrap()["mode"], "advantage");
    a["ability"] = json!("strength");
    assert_eq!(resolve("evade", &t, &a).unwrap()["mode"], "normal");
    a["speed"] = json!(0);
    assert_eq!(resolve("evade", &t, &a).unwrap()["kind"], "expired");
    a["speed"] = json!(30);
    a["incapacitated"] = json!(true);
    assert_eq!(resolve("evade", &t, &a).unwrap()["kind"], "expired");
}

pub(super) fn crawl(kind: &str, t: &Value, a: &Value, grant: &Value) -> Result<Option<u32>> {
    check(
        a["prone"] == true
            && grant["stand"] == t["righting_divisor"]
            && grant["near"] == t["close_distance_ft"]
            && t["outgoing_disadvantage"] == true,
    )?;
    match kind {
        "posture" => Ok(None),
        "travel" => Ok(Some(
            bounded(&a["feet"])?
                .checked_mul(num(&grant["crawl"])?)
                .and_then(|c| c.checked_add(num(&a["surcharge"]).ok()?))
                .ok_or(InvalidRequest)?,
        )),
        _ => Err(InvalidRequest),
    }
}

#[test]
fn posture_grant_uses_existing_movement_budget() {
    let p = json!({"righting_divisor":3,"requires_speed":true,"requires_positive_speed":true,"close_distance_ft":2,"outgoing_disadvantage":true});
    let g = json!({"stand":3,"near":2,"crawl":2});
    let t = json!({"requires_same_turn":true,"limit":"speed","requires_own_turn":true});
    let mut a = json!({"prone":true,"speed":30,"feet":5,"surcharge":2,"used":3,"extra":0});
    a["surcharge"] = json!(crawl("travel", &p, &a, &g).unwrap().unwrap());
    let m = resolve("travel", &t, &a).unwrap();
    assert_eq!(m["value"], 17);
    assert_eq!(m["left"], 10);
    a["used"] = json!(20);
    assert_eq!(crawl("posture", &p, &a, &g).unwrap(), None);
    assert_eq!(resolve("posture", &p, &a).unwrap()["value"], 10);
    a["used"] = json!(21);
    assert!(resolve("posture", &p, &a).is_err());
    assert!(crawl("travel", &p, &a, &json!({"stand":2,"near":2,"crawl":1})).is_err());
    a["prone"] = json!(false);
    assert!(crawl("travel", &p, &a, &g).is_err());
}
