//! Commit an action or reserve its form for a later observed trigger.
//! Magic and weapons still require their original settlement paths.
use super::*;

pub(super) fn reserve(menu: &Menu, t: &Value, a: &Value) -> Result<Value> {
    check(
        t["until"] == "next_start" && t["when"] == "after_trigger" && t["response"] == "respond",
    )?;
    let trigger = key(&a["trigger"])?;
    let choice = key(&a["choice"])?;
    let next = menu.forms.get(choice).ok_or(InvalidRequest)?;
    check(choice != "reserve" && (menu.roots.contains(&next.root) || choice == "travel"))?;
    if choice == "cast" {
        check(
            t["requires_concentration"] == true
                && t["pay_spell"] == "on_prepare"
                && t["eligible_casting_time"] == a["casting_time"]
                && yes(&a["paid"])?,
        )?;
        key(&a["spell"])?;
    } else {
        check(a.get("spell").is_none())?;
    }
    Ok(term(
        "held",
        "next_start",
        json!({"choice":choice,"trigger":trigger,"spell":a["spell"]}),
    ))
}

pub(super) fn resolve(kind: &str, t: &Value, a: &Value) -> Result<Value> {
    match kind {
        "interact" | "object" => {
            key(&a["object"])?;
            if kind == "interact" {
                check(
                    !yes(&a["requires_action"])?
                        && bounded(&a["used"])? < num(&t["free_limit"])?
                        && list(&t["during"])?.contains(&a["during"]),
                )?;
                return Ok(term("interaction", "turn_end", json!(1)));
            }
            check(t["decision_owner"] == "GM")?;
            if yes(&a["test"])? {
                return Ok(
                    json!({"kind":"check","roll":checks::test(&a["roll"],bounded(&a["dc"])?,a["helped"]==true,false)?}),
                );
            }
            return Ok(json!({"kind":"decision","result":key(&a["outcome"])?}));
        }
        "release" => {
            check(t["release_requires_action"] == false && yes(&a["owns"])?)?;
            return Ok(json!({"kind":"released"}));
        }
        "weapon" | "cast" => {
            if let Some(e) = a.get("equipment") {
                check(
                    kind == "weapon"
                        && t["per_attack_limit"] == 1
                        && list(&t["operations"])?.contains(&e["operation"])
                        && list(&t["timing"])?.contains(&e["timing"]),
                )?;
                key(&e["identity"])?;
            }
            return Ok(json!({"kind":"delegate","route":kind,"equipment":a["equipment"]}));
        }
        _ => {}
    }
    key(&a["target"])?;
    check(bounded(&a["distance"])? <= num(&t["distance_ft"])?)?;
    let strength: i32 = unpack(&a["strength"])?;
    let proficiency: i32 = unpack(&a["proficiency"])?;
    check((-10..=30).contains(&strength) && (1..=30).contains(&proficiency))?;
    if kind == "strike" {
        check(
            t["resolution"] == "attack_roll"
                && t["hit_terms"] == json!(["strength", "proficiency"])
                && t["damage_term"] == "strength",
        )?;
        let mut roll = a["roll"].clone();
        check(roll.is_object())?;
        roll["modifier"] = json!(strength + proficiency);
        let mut d = checks::test(&roll, bounded(&a["ac"])?, false, false)?;
        let exceptions: Vec<_> = t["natural"]
            .as_object()
            .ok_or(InvalidArtifact)?
            .values()
            .collect();
        check(exceptions.len() == 2)?;
        let (hit, critical) = resolve_face(&json!({"natural":exceptions}), &mut d)?;
        let base: i32 = unpack(&t["damage_base"])?;
        let amount = if hit {
            base.checked_add(strength).ok_or(InvalidArtifact)?.max(0)
        } else {
            0
        };
        return Ok(
            json!({"kind":"strike","roll":d,"hit":hit,"critical":critical,"damage":amount,"type":key(&t["damage_type"])?}),
        );
    }
    check(
        t["resolution"] == "save"
            && t["dc_terms"] == json!(["strength", "proficiency"])
            && list(&t["save_abilities"])?.contains(&a["ability"]),
    )?;
    let larger: i32 = unpack(&a["size_delta"])?;
    check(larger <= unpack::<i32>(&t["max_size_steps_larger"])? && larger >= -5)?;
    if yes(&t["requires_free_hand"])? {
        check(yes(&a["free_hand"])?)?;
    }
    let dc = u32::try_from(
        unpack::<i32>(&t["base_dc"])?
            .checked_add(strength + proficiency)
            .ok_or(InvalidArtifact)?,
    )
    .map_err(|_| InvalidRequest)?;
    let save = checks::test(&a["roll"], dc, false, false)?;
    let mut out = match kind {
        "seize" => {
            check(
                t["escape_dc"] == "same"
                    && t["on_failure"] == json!(["grappled"])
                    && t["speed_ft"] == 0,
            )?;
            term("grappled", "removed", json!(dc))
        }
        "displace" => {
            check(list(&t["on_failure"])?.contains(&a["choice"]))?;
            match key(&a["choice"])? {
                "prone" => term("prone", "removed", Value::Null),
                "push_5_feet" => json!({"kind":"push_away","feet":5}),
                _ => return Err(InvalidRequest),
            }
        }
        _ => return Err(InvalidRequest),
    };
    if save["success"] == true {
        out = json!({"kind":"saved"});
    }
    out["roll"] = save;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn grab_keeps_the_original_dc() {
        let mut a = json!({"target":"b","strength":3,"proficiency":2,"size_delta":1,"distance":5,"ability":"dexterity","free_hand":true,
            "roll":{"modifier":2,"faces":[10],"advantage":false,"disadvantage":false}});
        let t = json!({"base_dc":8,"dc_terms":["strength","proficiency"],"max_size_steps_larger":1,"resolution":"save",
            "save_abilities":["strength","dexterity"],"requires_free_hand":true,"distance_ft":5,"on_failure":["grappled"],"speed_ft":0,"escape_dc":"same"});
        assert_eq!(resolve("seize", &t, &a).unwrap()["value"], 13);
        a["roll"]["faces"] = json!([11]);
        assert_eq!(resolve("seize", &t, &a).unwrap()["kind"], "saved");
        for (k, v) in [
            ("size_delta", json!(2)),
            ("distance", json!(6)),
            ("free_hand", json!(false)),
            ("ability", json!("charisma")),
        ] {
            let mut b = a.clone();
            b[k] = v;
            assert!(resolve("seize", &t, &b).is_err());
        }
    }
    #[test]
    fn no_critical_doubling_of_flat_damage() {
        let t = json!({"distance_ft":5,"resolution":"attack_roll","damage_base":1,"damage_term":"strength","damage_type":"Bludgeoning","hit_terms":["strength","proficiency"],
          "natural":{"1":{"natural_roll":1,"hits":false,"critical":false},"20":{"natural_roll":20,"hits":true,"critical":true}}});
        let mut a = json!({"target":"b","ac":35,"distance":5,"strength":3,"proficiency":2,"roll":{"faces":[20],"advantage":false,"disadvantage":false}});
        let r = resolve("strike", &t, &a).unwrap();
        assert_eq!(r["damage"], 4);
        assert_eq!(r["critical"], true);
        a["ac"] = json!(1);
        a["roll"]["faces"] = json!([1]);
        assert_eq!(resolve("strike", &t, &a).unwrap()["damage"], 0);
    }
    #[test]
    fn free_once() {
        let t = json!({"during":["move","action"],"free_limit":1});
        let mut a = json!({"object":"gate","requires_action":false,"used":0,"during":"move"});
        assert!(resolve("interact", &t, &a).is_ok());
        a["used"] = json!(1);
        assert!(resolve("interact", &t, &a).is_err());
    }
}
