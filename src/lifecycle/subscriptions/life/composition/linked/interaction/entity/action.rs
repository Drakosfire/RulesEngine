//! Native attack, save, allocation and life operations with a derived actor.
use super::*;

fn available(actors: &Value, id: &str) -> Result<()> {
    let a = &actors[id];
    check(
        a["state"]["target"] == id
            && a["actor"]["dead"] != true
            && (!a["origin"].is_object() || a["origin"]["present"] == true),
    )
}

pub(super) fn hurt(
    life: &Life,
    policy: &Policy,
    actors: &mut Value,
    id: &str,
    e: &Value,
) -> Result<Value> {
    available(actors, id)?;
    let a = &mut actors[id];
    let amount = num(&e["amount"])?;
    let kind = key(&e["damage_type"])?;
    let critical = flag(&e["critical"])?;
    let f = &a["survival"];
    if f.is_object() && !critical && f["excluded_damage_type"] != kind {
        let h = policy.allocate(unpack(&a["state"])?, kind, amount)?;
        if h.hp == 0 {
            let dc = num(&f["dc_base"])?
                .checked_add(h.taken.try_into().map_err(|_| InvalidRequest)?)
                .ok_or(InvalidRequest)?;
            let roll = &e["survival"];
            check(roll["modifier"] == a["abilities"]["Con"][2])?;
            let outcome = contributions::contest(roll, false, false, 0)?;
            if saved(
                &roll["ability"],
                &f["save_ability"],
                outcome["total"].as_i64().ok_or(InvalidRequest)?,
                dc,
            )? {
                a["state"]["hp"] = f["after_success_hp"].clone();
                a["state"]["temporary"] = json!(h.temporary);
                return Ok(json!({"survived":true,"allocation":h,"dc":dc}));
            }
        } else {
            check(e.get("survival").is_none())?
        }
    } else {
        check(e.get("survival").is_none())?
    }
    impact(life, policy, a, id, &json!({"kind":kind}), amount, critical)
}

pub(super) fn execute(
    life: &Life,
    policy: &Policy,
    sources: &Sources,
    actors: &mut Value,
    e: &Value,
    spent: &mut query::Spent,
) -> Result<Value> {
    let who = key(&e["actor"])?;
    let a = actors[who].clone();
    let activity = key(&e["activity"])?;
    let mut cost = e.clone();
    cost["kind"] = json!("perform");
    cost["action"] = json!("Action");
    cost["method"] = json!("Attack");
    let hits = list(&e["strikes"])?;
    let multiple = activity == "multi";
    let burst = multiple || activity == "burst";
    let expected = if multiple {
        num(&a["multi_count"])?
    } else {
        u32::from(!burst)
    };
    check(hits.len() == expected as usize && burst == e.get("burst").is_some())?;
    cost["attacks"] = json!(expected.max(1));
    check(
        control::permits(sources, &cost)?
            && context::allow(sources, &cost, spent)?
            && context::perform(sources, &cost, spent)?["allowed"] == true,
    )?;
    let mut trace = vec![];
    for hit in hits {
        let target = key(&hit["target"])?;
        available(actors, target)?;
        let attack = &a["actions"][key(&hit["weapon"])?];
        check(target != who && (multiple || hit["weapon"] == activity) && attack.is_object())?;
        let distance = num(&hit["feet"])?;
        let mut test = hit.clone();
        test["test"] = json!("attack");
        let bonus = if attack["attack_from_caster"] == true {
            &a["spell_attack"]
        } else {
            &attack["attack_bonus"]
        };
        check(hit["roll"]["modifier"] == *bonus)?;
        if distance > num(&attack["range"])? {
            check(distance <= num(&attack["long"])?)?;
            test["roll"]["disadvantage"] = json!(true);
        }
        let mut roll = context::resolve(sources, actors, who, &test)?;
        roll["success"] = json!(
            roll["total"].as_i64().ok_or(InvalidRequest)? >= i64::from(num(&actors[target]["ac"])?)
        );
        let (landed, crit) = resolve_face(&a, &mut roll)?;
        let mut result = json!({"roll":roll,"critical":crit});
        if landed {
            let dice = num(&attack["dice"])? * if crit { 2 } else { 1 };
            let bonus = num(&attack["bonus"])?
                + if attack["add_level"] == true {
                    num(&a["level"])?
                } else {
                    0
                };
            let amount = pool(&hit["dice"], dice, num(&attack["sides"])?)? + bonus;
            let mut wound = json!({"amount":amount,"damage_type":attack["kind"],"critical":crit});
            if let Some(x) = hit.get("survival") {
                wound["survival"] = x.clone();
            }
            result["impact"] = hurt(life, policy, actors, target, &wound)?;
        } else {
            check(hit.get("dice").is_none())?;
        }
        trace.push(result);
    }
    let mut area = json!({});
    if burst {
        let rule = &a["burst"];
        let b = &e["burst"];
        check(b["complete"] == true && b["cone"] == rule["cone"])?;
        let amount = pool(&b["dice"], num(&rule["dice"])?, num(&rule["sides"])?)?;
        for row in list(&b["members"])? {
            let target = key(&row["actor"])?;
            check(target != who && area.get(target).is_none() && row["inside"] == true)?;
            let test = json!({"test":"save","roll":row["save"]});
            let result = context::resolve(sources, actors, target, &test)?;
            let pass = saved(
                &row["save"]["ability"],
                &rule["save"],
                result["total"].as_i64().ok_or(InvalidRequest)?,
                num(&a["dc"])?,
            )?;
            let mut wound = json!({"amount":if pass{amount/num(&rule["divide"])?}else{amount},"damage_type":rule["kind"],"critical":false});
            if let Some(x) = row.get("survival") {
                wound["survival"] = x.clone();
            }
            area[target] = hurt(life, policy, actors, target, &wound)?;
        }
    }
    Ok(json!({"strikes":trace,"area":area}))
}
