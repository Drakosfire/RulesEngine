//! Instant transitions carry their own collision and payment policies.
use super::*;

pub(in super::super) fn instant(ctx: &Context, sources: &Sources, e: &Value) -> Result<Value> {
    let s = &sources[key(&e["source"])?];
    let q = ctx.q;
    let actors = &q["actors"];
    check(e["kind"] == s.terms["immediate"] && s.effective())?;
    if let Some(rule) = s.terms.get("compel") {
        let who = key(&e["actor"])?;
        check(
            e["actor"] == q["target"]
                && e["visible"] == true
                && num(&e["feet"])? <= num(&rule["range"])?,
        )?;
        if !boundary::denied(sources, e, actors, "effect", Some(s.level))?.is_empty() {
            return Ok(json!({"allowed":false}));
        }
        let saved = check_roll(q, &e["save"], &rule["ability"], false)?;
        let n = num(&rule["count"])? + (s.level - num(&rule["base"])?) * num(&rule["growth"])?;
        let amount = pool(&e["dice"], n, num(&rule["sides"])?)?
            / if saved { num(&rule["divisor"])? } else { 1 };
        let wound = impact(
            ctx.life,
            ctx.policy,
            &mut actors[who].clone(),
            who,
            rule,
            amount,
            false,
        )?;
        let reaction =
            !saved && flag(&e["reaction_available"])? && flag(&e["can_react_after_damage"])?;
        let feet = if reaction {
            let route = &e["route"];
            check(route["safest"] == true && route["away"] == true && route["maximum"] == true)?;
            if legal(sources, route, actors, who)? {
                num(&route["feet"])?
            } else {
                0
            }
        } else {
            0
        };
        return Ok(json!({"damage":wound,"reaction":reaction,"feet":feet}));
    }
    let r = &s.terms["travel"];
    check(e["actor"] == s.caster && r.is_object())?;
    let list_in = list(&e["companions"])?;
    let limit = r.get("companions").map(num).transpose()?.unwrap_or(0);
    check(list_in.len() <= limit as usize)?;
    let mut people = vec![s.caster];
    for person in list_in {
        let who = key(&person["id"])?;
        check(!people.contains(&who) && actors[who].is_object() && person["willing"] == true)?;
        if let Some(max) = r.get("near") {
            check(num(&person["feet"])? <= num(max)?)?;
        }
        people.push(who);
    }
    let dest = &e["destination"];
    if r["sanctuary"] == true {
        if flag(&e["designate"])? {
            check(list_in.is_empty() && e["present"] == true)?;
            return Ok(json!({"designate":key(&e["site"])?,"caster":s.caster}));
        }
        if e["sanctuary"].is_null() {
            check(e.get("sanctuary").is_some())?;
            return Ok(json!({"arrival":false}));
        }
        check(key(&e["sanctuary"])? == key(dest)?)?;
    }
    let channel = if r["plane"] == true {
        let f = &q["material"];
        check(
            e["hands_linked"] == true
                && e["same_plane"] == false
                && f["owner"] == s.caster
                && f["eligible"] == true
                && f["revision"] == q["revision"]
                && f["plane"] == e["plane"]
                && num(&f["gp"])? >= num(&r["gp"])?,
        )?;
        key(&e["plane"])?;
        key(&f["id"])?;
        check(if e["circle"] == true {
            e["known_sigil"] == true
        } else {
            e["circle"] == false && e["gm_choice"] == true
        })?;
        "planar"
    } else {
        if let Some(max) = r.get("range") {
            check(num(&e["feet"])? <= num(max)?)?;
        }
        if r["visible"] == true {
            check(e["visible"] == true)?;
        }
        if let Some(modes) = r.get("selection") {
            check(list(modes)?.contains(&e["selection"]))?;
        }
        "teleport"
    };
    key(dest)?;
    // No physical sweep. Only attested applicable spell or endpoint exclusions.
    for port in ["casting", "effect", channel] {
        if !boundary::denied(sources, e, actors, port, Some(s.level))?.is_empty() {
            return Ok(json!({"allowed":false}));
        }
    }
    let mut occupied = false;
    let mut arrivals = json!({});
    for who in &people {
        let at = &e["arrivals"][*who];
        let space = key(&at["space"])?;
        if let Some(causes) = r.get("blocked") {
            check(at["status"] == "open" || list(causes)?.contains(&at["status"]))?;
            occupied |= at["status"] != "open";
            if *who != s.caster {
                check(num(&at["offset"])? <= num(&r["arrival"])?)?;
            }
        } else {
            check(at["status"] == "open")?;
        }
        if r["sanctuary"] == true
            || (r["plane"] == true && e["circle"] == true && flag(&e["small"])?)
        {
            check(at["nearest"] == true)?;
        } else if *who == s.caster && r["plane"] != true {
            check(at["space"] == *dest)?;
        }
        arrivals[*who] = json!(space);
    }
    if occupied {
        let pool_rule = &r["collision"];
        let n = pool(
            &e["dice"],
            num(&pool_rule["count"])?,
            num(&pool_rule["sides"])?,
        )?;
        let mut harms = json!({});
        for who in people {
            harms[who] = impact(
                ctx.life,
                ctx.policy,
                &mut actors[who].clone(),
                who,
                pool_rule,
                n,
                false,
            )?;
        }
        return Ok(json!({"arrival":false,"damage":harms}));
    }
    check(e.get("dice").is_none())?;
    Ok(
        json!({"arrivals":arrivals,"cost":r["cost"],"crosses":r["crosses"],"equipment":r["equipment"],"provokes":r["provokes"]}),
    )
}
