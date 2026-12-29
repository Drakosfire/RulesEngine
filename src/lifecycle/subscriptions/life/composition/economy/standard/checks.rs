//! Observations are supplied by the host. A failed check is a complete
//! action, while an impossible attempt has no receipt or payment.
use super::*;

pub(super) fn test(roll: &Value, dc: u32, add: bool, subtract: bool) -> Result<Value> {
    check(dc > 0 && dc <= 100000)?;
    let mut d = contributions::contest(roll, add, subtract, 0)?;
    d["dc"] = json!(dc);
    d["success"] = json!(d["total"].as_i64().ok_or(InvalidRequest)? >= i64::from(dc));
    Ok(d)
}
fn skill(t: &Value, a: &Value) -> Result<()> {
    check(
        list(&t["skills"])?.contains(&a["skill"])
            || a["gm_skill"] == true && key(&a["skill"]).is_ok(),
    )
}

pub(super) fn resolve(kind: &str, t: &Value, a: &Value) -> Result<Value> {
    let mut adv = false;
    let mut dis = false;
    let target = || key(&a["target"]);
    let dc = match kind {
        "assist_attack" | "assist_roll" => {
            check(
                t["roll_modifier"] == "advantage"
                    && t["until"] == "next_start"
                    && yes(&a["eligible"])?,
            )?;
            target()?;
            if kind == "assist_attack" {
                check(
                    t["consume"] == "next_allied_attack"
                        && bounded(&a["distance"])? <= num(&t["range_ft"])?,
                )?;
            } else {
                check(t["consume"] == "next_matching_check" && yes(&a["proficient"])?)?;
                key(&a["skill"])?;
            }
            return Ok(term(
                kind,
                "next_start",
                if kind == "assist_roll" {
                    a["skill"].clone()
                } else {
                    Value::Null
                },
            ));
        }
        "first_aid" => {
            target()?;
            check(
                t["target_hp"] == 0
                    && a["hp"] == 0
                    && yes(&a["dying"])?
                    && t["remains_unconscious"] == true,
            )?;
            num(&t["dc"])?
        }
        "conceal" => {
            check(
                t["grants_invisible_while_hidden"] == true
                    && t["discovery_dc"] == "total"
                    && t["out_of_enemy_sight"] == true
                    && yes(&a["unseen"])?
                    && (list(&t["qualifying_cover"])?.contains(&a["cover"])
                        || t["obscured_alternative"] == true && a["cover"] == "obscured"),
            )?;
            num(&t["dc"])?
        }
        "request" => {
            target()?;
            key(&a["intent"])?;
            check(!yes(&a["retry_blocked"])?)?;
            let disposition = key(&a["disposition"])?;
            match disposition {
                "willing" | "unwilling" => {
                    check(a.get("roll").is_none())?;
                    return Ok(json!({"kind":"decision","result":key(&t[disposition])?}));
                }
                "hesitant" => {}
                _ => return Err(InvalidRequest),
            }
            skill(t, a)?;
            match key(&t["attitude_modifiers"][key(&a["attitude"])?])? {
                "advantage" => adv = true,
                "disadvantage" => dis = true,
                "normal" => {}
                _ => return Err(InvalidArtifact),
            }
            match a.get("dc") {
                Some(d) => bounded(d)?,
                None => {
                    check(t["default_dc"] == "max_floor_intelligence")?;
                    num(&t["default_dc_floor"])?.max(bounded(&a["intelligence"])?)
                }
            }
        }
        "discover" | "recall" => {
            skill(t, a)?;
            if let Some(hidden) = a.get("hidden_dc") {
                target()?;
                check(kind == "discover" && a["skill"] == "Perception")?;
                bounded(hidden)?
            } else {
                bounded(&a["dc"])?
            }
        }
        "escape" => {
            target()?;
            check(list(&t["skills"])?.contains(&a["skill"]))?;
            bounded(&a["escape_dc"])?
        }
        "ruling" => {
            check(t["decider"] == "GM")?;
            key(&a["intent"])?;
            if !yes(&a["test"])? {
                check(a.get("roll").is_none())?;
                return Ok(json!({"kind":"decision","result":key(&a["outcome"])?}));
            }
            key(&a["skill"])?;
            bounded(&a["dc"])?
        }
        _ => return Err(InvalidRequest),
    };
    let helped = a["helped"] == true;
    let d = test(&a["roll"], dc, adv || helped, dis)?;
    let passed = d["success"] == true;
    let mut out = match kind {
        "first_aid" if passed => term("stable", "removed", Value::Null),
        "conceal" if passed => term("hidden", "removed", d["total"].clone()),
        "discover" if passed && a.get("hidden_dc").is_some() => json!({"kind":"found"}),
        "escape" if passed => json!({"kind":"escaped"}),
        "request" if !passed => term(
            "retry",
            "elapsed",
            json!(bounded(
                a.get("wait_hours")
                    .unwrap_or(&t["default_retry_wait_hours"])
            )?),
        ),
        _ => json!({"kind":"check"}),
    };
    out["roll"] = d;
    out["assisted"] = json!(helped);
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    fn roll() -> Value {
        json!({"advantage":false,"disadvantage":false,"modifier":3,"faces":[12]})
    }
    #[test]
    fn equality_opposition_and_missing_die() {
        let r = roll();
        assert_eq!(test(&r, 15, true, true).unwrap()["success"], true);
        assert!(test(&r, 15, true, false).is_err());
        assert_eq!(test(&r, 16, false, false).unwrap()["success"], false);
    }
    #[test]
    fn search_uses_hidden_total() {
        let t = json!({"grants_invisible_while_hidden":true,"discovery_dc":"total","dc":15,"qualifying_cover":["total"],"out_of_enemy_sight":true});
        let mut a = json!({"unseen":false,"roll":roll(),"cover":"total"});
        assert!(resolve("conceal", &t, &a).is_err());
        a["unseen"] = json!(true);
        let hidden = resolve("conceal", &t, &a).unwrap();
        assert_eq!(hidden["value"], 15);
        let search = json!({"hidden_dc":hidden["value"],"target":"h","skill":"Perception","dc":2,"roll":roll()});
        let table = json!({"skills":["Perception"]});
        assert_eq!(
            resolve("discover", &table, &search).unwrap()["kind"],
            "found"
        );
        assert!(resolve("recall", &table, &search).is_err());
    }
    #[test]
    fn help_does_not_stack_and_can_cancel_attitude() {
        let t = json!({"attitude_modifiers":{"hostile":"disadvantage"},"default_dc":"max_floor_intelligence","default_dc_floor":15,"default_retry_wait_hours":24,"skills":["Persuasion"]});
        let mut a = json!({"attitude":"hostile","intelligence":16,"intent":"parley","target":"x","retry_blocked":false,
        "disposition":"hesitant","helped":true,"skill":"Persuasion","roll":roll()});
        let out = resolve("request", &t, &a).unwrap();
        assert_eq!(out["value"], 24);
        assert_eq!(out["roll"]["dc"], 16);
        a["retry_blocked"] = json!(true);
        assert!(resolve("request", &t, &a).is_err());
    }
    #[test]
    fn help_expires_or_fails_before_application() {
        let t = json!({"range_ft":5,"roll_modifier":"advantage","until":"next_start","consume":"next_allied_attack"});
        for n in [5, 6] {
            assert_eq!(
                resolve(
                    "assist_attack",
                    &t,
                    &json!({"target":"t","distance":n,"eligible":true})
                )
                .is_ok(),
                n == 5
            );
        }
        assert!(resolve("assist_roll",&json!({"roll_modifier":"advantage","until":"next_start","consume":"next_matching_check"}),&json!({"skill":"Arcana","eligible":true,"target":"t","proficient":false})).is_err());
    }
}
