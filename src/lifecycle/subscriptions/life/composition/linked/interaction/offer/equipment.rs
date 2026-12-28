//! Trusted actor observations choose occurrences. A grant supplies only
//! its opportunity, payment and roll contributions. No snapshot mutation.
use super::*;
mod mastery;

fn has(w: &Value, name: &str) -> bool {
    w["traits"]
        .as_array()
        .is_some_and(|a| a.iter().any(|v| v == name))
}
fn debit(stock: &mut Value, n: u32) -> Result<()> {
    *stock = json!(num(stock)?.checked_sub(n).ok_or(InvalidRequest)?);
    Ok(())
}

fn spend(
    t: &Value,
    q: &Value,
    l: &mut Value,
    w: &Value,
    h: &Value,
    actor: &Value,
    sources: &Sources,
) -> Result<bool> {
    let who = key(&q["recipient"])?;
    let turn = num(&q["turn"])?;
    check(turn > 0 && l["turn"] == turn && l["owner"] == q["owner"])?;
    let extra = h.get("extra").map(key).transpose()?;
    if who != q["owner"] {
        check(extra.is_none())?;
        return Ok(false);
    }
    check(actor["can_act"] == true)?;
    if extra == Some("split") {
        let last = &l["split"][who];
        check(
            last["turn"] == turn
                && last["slot"] == h["weapon"]
                && last["target"] != h["target"]
                && last["event"] == h["from"]
                && h["mode"] == "melee"
                && l["split_used"][who] != turn
                && num(&q["between"][key(&last["target"])?][key(&h["target"])?])?
                    <= num(&last["feet"])?
                && q["actors"][key(&h["target"])?]["actor"]["scope"] != "object",
        )?;
        l["split_used"][who] = json!(turn);
        return Ok(true);
    }
    let mut activation = "Action";
    if extra == Some("light") {
        let first = &l["light"][who];
        check(
            first["turn"] == turn
                && first["slot"] != h["weapon"]
                && has(w, "Light")
                && l["light_used"][who] != turn,
        )?;
        let nick = first["free"] == true || h["free_light"] == true;
        if !nick {
            activation = "Bonus Action";
            check(l["available"][activation] == true)?;
            l["available"][activation] = json!(false);
        }
        l["light_used"][who] = json!(turn);
    } else {
        check(extra.is_none())?;
        let mut limit = num(&t["base"])?;
        for tier in list(&t["tiers"])? {
            if tier["class"] == actor["class"]
                && num(&actor["class_level"])? >= num(&tier["level"])?
            {
                limit = limit.max(num(&tier["count"])?);
            }
        }
        if l["available"]["Action"] == true {
            check(q["index"] == 0 && l["attack"]["active"] != true)?;
            l["available"]["Action"] = json!(false);
            l["attack"] = json!({"id":key(&q["parent"])?,"kind":"Attack","active":true,
                "replaceable":true,"limit":limit,"used":0,"maneuver_used":false,"turn":turn});
        }
        let attack = &mut l["attack"];
        let used = num(&attack["used"])?;
        check(
            attack["turn"] == turn
                && attack["kind"] == "Attack"
                && attack["active"] == true
                && attack["id"] == key(&q["parent"])?
                && attack["limit"] == limit
                && used < limit
                && q["index"] == used,
        )?;
        attack["used"] = json!(used + 1);
        if has(w, "Light") {
            l["light"][who] = json!({"turn":turn,"slot":h["weapon"],"free":h["free_light"]==true});
        }
    }
    let event = json!({"kind":"perform","actor":who,"action":activation,"turn":turn});
    check(context::allow(sources, &event, &Set::new())?)?;
    Ok(extra.is_some())
}

pub(super) fn resolve(
    frame: (&Life, &Policy),
    grant: &Value,
    q: &Value,
    l: &mut Value,
    sources: &Sources,
    programs: &Value,
    probe: bool,
) -> Result<Value> {
    let who = key(&q["recipient"])?;
    let actor = &q["actors"][who];
    let own = q["owner"] == who;
    let table = if own {
        grant
    } else {
        let p = &programs[key(&actor["attack_program"])?];
        check(list(&p["held"])?.is_empty() && p["ports"]["offer"]["action"] == "Attack")?;
        &p["ports"]["offer"]
    };
    check(own || q.get("strike").is_none())?;
    let sheet = &actor["equipment"];
    check(
        num(&sheet["revision"])? > 0
            && sheet["revision"] == actor["sheet_revision"]
            && key(&sheet["version"])? == key(&actor["reading"])?
            && key(&actor["class"])? == key(&sheet["class"])?
            && actor["class_level"] == sheet["class_level"]
            && actor["actor"]["scope"] != "object",
    )?;
    let h = if own {
        &q["strike"]
    } else {
        &q["response"]["strike"]
    };
    let target = key(&h["target"])?;
    let mode = key(&h["mode"])?;
    check(h.get("free_light").is_none() && q["targets"][target].is_object())?;
    let rules = &table["rules"];
    let mut terms = grant.clone();
    let mut request = q.clone();
    request["response"]["strike"] = h.clone();
    let mut selected = h.clone();
    let mut reach = num(&table["unarmed"]["range"])?;
    if own && mode == "melee" {
        reach = reach
            .checked_add(num(&actor["own_melee_bonus"])?)
            .ok_or(InvalidRequest)?;
    }
    let mut w = Value::Null;
    let mut effect = Value::Null;
    let mut heavy = false;
    let mut slot = "unarmed";
    if h["kind"] == "unarmed" {
        check(
            h.get("mastery").is_none()
                && h.get("extra").is_none()
                && sheet["choices"]["unarmed"].is_object(),
        )?;
        request["actors"][who]["unarmed"] = sheet["choices"]["unarmed"].clone();
        terms["unarmed"]["range"] = json!(reach);
    } else {
        check(h["kind"] == "weapon")?;
        slot = key(&h["weapon"])?;
        let choice = &sheet["choices"][slot];
        w = table["weapons"][key(&choice["item"])?].clone();
        let grip = num(&h["hands"])?;
        let stock = &mut l["stock"][who];
        let hands = num(&stock["hands"])?;
        check(
            w.is_object()
                && (1..=2).contains(&grip)
                && grip <= hands
                && hands <= 2
                && stock["ready"][slot] == true
                && num(&stock["quantity"][slot])? > 0,
        )?;
        if has(&w, "Two-Handed") && !(w["mounted"] == true && flag(&actor["mounted"])?) {
            check(grip == num(&rules["hands"]["hands_required_when_attacking"])?)?;
        }
        match mode {
            "melee" => {
                check(w["delivery"] == "Melee")?;
                if has(&w, "Reach") {
                    reach = reach
                        .checked_add(num(&rules["reach"]["added_feet"])?)
                        .ok_or(InvalidRequest)?;
                }
                if has(&w, "Versatile") && grip == 2 {
                    w["sides"] = w["alternate"]["sides"].clone();
                    w["dice"] = w["alternate"]["dice"].clone();
                }
            }
            "thrown" => {
                check(has(&w, "Thrown"))?;
                debit(&mut stock["quantity"][slot], 1)?;
            }
            "ranged" => {
                check(w["delivery"] == "Ranged" && hands == 2)?;
                let ammo = key(&w["ammo"])?;
                debit(
                    &mut stock["ammo"][ammo],
                    num(&rules["ammunition"]["per_ranged_attack"])?,
                )?;
                if has(&w, "Loading") {
                    let activation = if !own {
                        &q["event"]
                    } else if h.get("extra").is_some() {
                        &q["event"]
                    } else {
                        &q["parent"]
                    };
                    check(stock["loaded"][slot] != *activation)?;
                    stock["loaded"][slot] = activation.clone();
                }
            }
            _ => return Err(InvalidRequest),
        }
        if has(&w, "Heavy") {
            let rule = &rules["heavy"];
            let attr = key(&rule["score_by_category"][key(&w["delivery"])?])?;
            heavy = num(&sheet["scores"][attr])? < num(&rule["minimum_score"])?;
        }
        if h["mastery"] == true {
            check(choice["mastered"] == true)?;
            effect = table["effects"][key(&w["mastery"])?].clone();
            check(
                effect.is_object()
                    && effect.get("save_ability").is_none()
                    && effect.get("requires_miss").is_none(),
            )?;
            selected["free_light"] = json!(effect["requires_light_extra_attack"] == true);
        } else {
            check(h.get("mastery").is_none() || h["mastery"] == false)?;
        }
        let ability = key(&choice["ability"])?;
        if has(&w, "Finesse") {
            check(list(&rules["finesse"]["choices"])?.contains(&choice["ability"]))?;
        } else {
            check(
                rules["bonus"]["default_ability"][key(&w["delivery"])?.to_lowercase()] == ability,
            )?;
        }
        let score = num(&sheet["scores"][ability])?;
        let m: i32 = unpack(&table["modifiers"][score.to_string()])?;
        let prof = if flag(&choice["trained"])? {
            num(&sheet["proficiency"])?
        } else {
            0
        };
        check(prof <= 30)?;
        terms["weapons"][slot] = w.clone();
        request["actors"][who]["weapons"][slot] = json!({"available":true,"reach":reach,"ability":ability,
            "bonus":m+prof as i32,"modifier":if w.get("fixed").is_some(){0}else{m},
            "dice":w["dice"],"sides":w["sides"],"kind":w["kind"]});
    }
    if spend(table, q, l, &w, &selected, actor, sources)? {
        let value = &mut request["actors"][who]["weapons"][slot]["modifier"];
        *value = json!(unpack::<i32>(value)?.min(0));
    }
    let obs = &mut request["targets"][target];
    mastery::consume(l, who, target, obs, q)?;
    if heavy {
        obs["disadvantage"] = json!(true);
    }
    let mut result = strike::apply(frame, &terms, &request, l, sources, probe)?;
    if probe {
        return Ok(result);
    }
    mastery::apply(&effect, q, h, l, &mut result)?;
    Ok(result)
}
