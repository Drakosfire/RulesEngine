//! Apply source-scoped instructions over the shared timeline. An instruction
//! names a host-reviewed intent, never an executable callback or prose parser.
use super::*;
mod choice;
pub(super) use choice::decide;

fn pass(r: &Value, dc: u32, row: &Value) -> Result<bool> {
    let fighting = if r["authority"].is_object() && row.get("taken").is_none() {
        flag(&row["fighting"])?
    } else {
        false
    };
    check_roll(
        &json!({"grant":{"dc":dc}}),
        &row["save"],
        &r["save"],
        fighting,
    )
}

fn tier(s: &mut Origin, rule: &Value, start: u32) -> Result<()> {
    if rule.get("next_turn").is_some() {
        s.permanent = true;
    }
    if let Some(values) = rule.get("tiers") {
        if let Some(v) = (1..=s.level).rev().find_map(|n| values.get(n.to_string())) {
            if v.is_null() {
                s.permanent = true;
            } else {
                s.expiry = start.checked_add(num(v)?).ok_or(InvalidRequest)?;
            }
        }
    }
    Ok(())
}

pub(super) fn attach(
    sources: &mut Sources,
    input: &Value,
    actors: &Value,
    primary: bool,
) -> Result<()> {
    let id = key(&input["cast"])?;
    let s = &sources[id];
    let Some(r) = s.terms.get("constraint") else {
        return Ok(());
    };
    let dc = num(if primary {
        &input["grant"]["dc"]
    } else {
        &input["dc"]
    })?;
    check(dc > 0)?;
    let mut data = json!({"dc":dc,"subjects":{},"focus":s.data["focus"]});
    let selected = list(&input["subjects"])?;
    check(!selected.is_empty())?;
    if let Some(limit) = r.get("limit").filter(|v| !v.is_null()) {
        let n = if r.get("extra").is_some() {
            (s.level - num(&r["base"])?) * num(&r["extra"])?
        } else {
            0
        };
        check(selected.len() <= (num(limit)? + n) as usize)?;
    }
    if let Some(t) = r.get("table") {
        check(input["complete"] == true && num(&input["center_feet"])? <= num(&r["range"])?)?;
        let radius = num(&t["radius"])? + (s.level - num(&t["base"])?) * num(&t["growth"])?;
        data["radius"] = json!(radius);
    }
    if let Some(opts) = r.get("next_turn") {
        let word = key(&input["option"])?;
        check(opts.get(word).is_some() && input["spoken"] == true)?;
        data["directive"] = opts[word].clone();
    }
    if let Some(n) = r.get("words") {
        let text = &input["instruction"];
        let words = num(&text["words"])?;
        check(
            words > 0
                && words <= num(n)?
                && text["achievable"] == true
                && text["obvious_damage"] == false,
        )?;
        data["course"] = json!(key(&text["id"])?);
    }
    let mut distinct = Set::new();
    for target in selected {
        let who = key(&target["actor"])?;
        let a = &actors[who];
        check(
            distinct.insert(who)
                && a["state"]["target"] == who
                && a["actor"]["scope"] != "object"
                && a["dead"] != true,
        )?;
        if r.get("table").is_some() {
            check(num(&target["radius_feet"])? <= num(&data["radius"])?)?;
        } else {
            check(target["visible"] == true && num(&target["feet"])? <= num(&r["range"])?)?;
        }
        if let Some(category) = r.get("category") {
            check(category == "Creature" || a["type"] == *category)?;
        }
        if let Some(condition) = r["condition"].as_str() {
            let mut cause = target.clone();
            cause["subject"] = json!(s.caster);
            if !boundary::denied(sources, &cause, actors, condition, None)?.is_empty() {
                continue;
            }
        }
        if !boundary::denied(sources, target, actors, "effect", Some(s.level))?.is_empty() {
            continue;
        }
        if r.get("words").is_some() || r.get("penalty").is_some() {
            let understood = flag(&target["understands"])?
                || sources.values().any(|other| {
                    communication::understood(other, who, &json!("heard"), &actors[s.caster])
                });
            let heard = flag(&target["hears"])?;
            if r.get("penalty").is_some() {
                data["course"] = json!(key(&input["instruction"]["id"])?);
                if !heard || !understood || flag(&input["instruction"]["certain_death"])? {
                    continue;
                }
            }
            check(heard && understood)?;
        }
        let saved = pass(r, dc, target)?;
        if saved
            || (r["condition"].is_string() && list(&a["immunities"])?.contains(&r["condition"]))
        {
            continue;
        }
        data["subjects"][who] = json!({"condition":r["condition"]});
        if r["next_turn"].is_object() {
            let next = num(&target["next_turn"])?;
            check(next > num(&input["turn"])?)?;
            data["subjects"][who]["due"] = json!(next);
        }
    }
    let s = sources.get_mut(id).ok_or(InvalidRequest)?;
    tier(s, r, num(&input["start"])?)?;
    s.data = data;
    close_empty(s)?;
    Ok(())
}

fn close_empty(s: &mut Origin) -> Result<()> {
    if s.data["subjects"]
        .as_object()
        .ok_or(InvalidRequest)?
        .is_empty()
    {
        s.live = false;
    }
    Ok(())
}
fn remove(s: &mut Origin, who: &str) -> Result<()> {
    s.data["subjects"]
        .as_object_mut()
        .ok_or(InvalidRequest)?
        .remove(who)
        .ok_or(InvalidRequest)?;
    close_empty(s)
}
fn subject(s: &Origin, who: &str) -> bool {
    s.effective() && s.data["subjects"].get(who).is_some()
}

pub(super) fn change(
    sources: &mut Sources,
    e: &Value,
    paid: &mut query::Spent,
    ctx: &movement::Context,
) -> Result<Value> {
    let id = key(&e["source"])?;
    let s = sources.get_mut(id).ok_or(InvalidRequest)?;
    let r = &s.terms["constraint"];
    let who = key(&e["actor"])?;
    let event = key(&e["kind"])?;
    let now = num(&e["turn"])?;
    check(r.is_object())?;
    if !s.effective() {
        return Ok(json!({"available":false}));
    }
    if event == "mute_link" || event == "unmute_link" {
        check(r["authority"].is_object() && who == s.caster)?;
        let by = key(&e["by"])?;
        if event == "mute_link" {
            check(s.link_blocks.insert(by.to_owned()))?;
        } else {
            check(s.link_blocks.remove(by))?;
        }
        return Ok(json!({"channel":s.link_blocks.is_empty()}));
    }
    if event == "direct" {
        check(who == s.caster)?;
        query::pay(e, who, &r["direction"], paid)?;
        check(r["direction"].is_string() && e["horizontal"] == true)?;
        let direction = key(&e["direction"])?;
        for (target, row) in s.data["subjects"].as_object_mut().ok_or(InvalidRequest)? {
            let due = num(&e["next"][target])?;
            check(due > now)?;
            row["direction"] = json!(direction);
            row["due"] = json!(due);
        }
        return Ok(json!({"direction":direction}));
    }
    if event == "order" || event == "delegate" {
        let to = key(&e["to"])?;
        check(r["authority"].is_object() && who == s.caster && subject(s, to))?;
        if !s.link_blocks.is_empty() || !flag(&e["same_plane"])? || !flag(&e["channel_open"])? {
            return Ok(json!({"delivered":false}));
        }
        let intent = key(&e["intent"])?;
        if event == "delegate" {
            for actor in [who, to] {
                check(
                    e["reaction_ready"][actor] == true
                        && paid.insert((
                            actor.to_owned(),
                            num(&e["cycle"][actor])?,
                            "Reaction".into(),
                        )),
                )?;
            }
            return Ok(json!({"use":[who,to],"reaction":intent}));
        }
        check(e["owner"] == who)?;
        s.data["subjects"][to]["order"] = json!(intent);
        return Ok(json!({"delivered":true,"cost":0}));
    }
    check(subject(s, who))?;
    let row = &mut s.data["subjects"][who];
    let ended = match event {
        "completed" => {
            if r["authority"].is_object() {
                check(row["order"].is_string() && row["order"] == e["intent"])?;
                row["order"] = Value::Null;
                false
            } else {
                check(r["words"].is_number() && s.data["course"] == e["intent"])?;
                true
            }
        }
        "harm" => {
            check(num(&e["taken"])? > 0)?;
            if r["retry"] == "damage" {
                pass(r, num(&s.data["dc"])?, e)?
            } else {
                check(matches!(
                    key(&e["relation"])?,
                    "caster" | "caster_ally" | "other"
                ))?;
                list(&r["breakers"])?.contains(&e["relation"])
            }
        }
        "moved" => {
            check(
                r["direction"].is_string()
                    && e["owner"] == who
                    && row["due"] == e["turn"]
                    && row["direction"] == e["direction"]
                    && e["safest"] == true
                    && e["maximum"] == true,
            )?;
            row["direction"] = Value::Null;
            row["due"] = Value::Null;
            pass(r, num(&s.data["dc"])?, e)?
        }
        "turn_end" => {
            check(who == e["owner"])?;
            if r["table"].is_object() {
                check(row["rolled"] == e["turn"])?;
                row["rolled"] = Value::Null;
                row["turn_rule"] = Value::Null;
                pass(r, num(&s.data["dc"])?, e)?
            } else {
                check(r["next_turn"].is_object() && row["due"] == e["turn"])?;
                true
            }
        }
        "breach" => {
            let pool_rule = &r["penalty"];
            let day = num(&e["day"])?;
            check(pool_rule.is_object() && e["counter_to_instruction"] == true)?;
            if !row["day"].is_null() {
                let last = num(&row["day"])?;
                check(day >= last)?;
                if last == day {
                    check(e.get("dice").is_none())?;
                    return Ok(json!({"damage":null}));
                }
            }
            row["day"] = json!(day);
            let total = pool(
                &e["dice"],
                num(&pool_rule["count"])?,
                num(&pool_rule["sides"])?,
            )?;
            // Each subsequent observed injury supplies the current host snapshot.
            let mut a = if let Some(current) = e.get("current") {
                current.clone()
            } else {
                ctx.q["actors"][who].clone()
            };
            let damage = impact(ctx.life, ctx.policy, &mut a, who, pool_rule, total, false)?;
            return Ok(json!({"damage":damage}));
        }
        "remedy" => list(&r["ending"])?.contains(&e["cause"]),
        _ => return Err(InvalidRequest),
    };
    if ended {
        remove(s, who)?;
    }
    Ok(json!({"ended":ended,"active":s.live}))
}

// A projected restriction must also gate the next proposed expenditure.
// Observed harm and forced displacement are facts, never voluntary actions.
pub(super) fn permits(sources: &Sources, e: &Value) -> Result<bool> {
    if !sources
        .values()
        .any(|s| s.effective() && s.terms["constraint"].is_object())
    {
        return Ok(true);
    }
    let (moves, cost) = match key(&e["kind"])? {
        "travel_step" | "leap" | "traverse" | "slip_free" => (true, ""),
        "command" | "task" if e["action"].is_string() => (false, key(&e["action"])?),
        "perform" => (false, key(&e["action"])?),
        "dash" | "direct" => (false, "Bonus Action"),
        "submerge" if e["fall"] == false => (true, "Bonus Action"),
        "escape" | "study" | "inspect" | "move_sensor" | "move_image" => (false, "Action"),
        "delegate" => (false, "Reaction"),
        _ => return Ok(true),
    };
    let who = key(&e["actor"])?;
    for s in sources.values().filter(|s| {
        subject(s, who)
            || (cost == "Reaction"
                && s.effective()
                && e["to"].as_str().is_some_and(|id| subject(s, id)))
    }) {
        let row = &s.data["subjects"][who];
        let r = &s.terms["constraint"];
        if r["next_turn"].is_object() && row["due"] == e["turn"] {
            let word = &s.data["directive"];
            if cost != "Reaction"
                && (word["ends_turn"] == true
                    || (moves && word["moves"] == false)
                    || (cost == "Action" && word["action"] == false)
                    || (cost == "Bonus Action" && word["bonus_action"] == false))
            {
                return Ok(false);
            }
            if moves && (word["route"].is_string() || word["movement"].is_string()) {
                check(e["qualifies"] == true)?;
            }
        }
        if let Some(table) = r.get("table") {
            if list(&table["blocked"])?.iter().any(|k| k == cost) {
                return Ok(false);
            }
            check(row["rolled"] == e["turn"])?;
            if (moves && row["turn_rule"]["moves"] == false)
                || (cost == "Action"
                    && (row["turn_rule"]["action"] == false
                        || row["turn_rule"]["melee"].is_string()))
            {
                return Ok(false);
            }
            if moves && row["turn_rule"]["direction"].is_string() {
                check(e["direction"] == row["turn_rule"]["direction"])?;
            }
        }
        if moves && row["direction"].is_string() && row["due"] == e["turn"] {
            check(e["direction"] == row["direction"] && e["safest"] == true)?;
        }
    }
    Ok(true)
}
pub(super) fn advance(
    sources: &mut Sources,
    now: u32,
    prior: u32,
    previous_owner: &str,
) -> Result<()> {
    for s in sources
        .values_mut()
        .filter(|s| s.live && s.terms["constraint"].is_object())
    {
        let active = s.effective();
        let next = s.terms["constraint"]["next_turn"].is_object();
        let mut finished = vec![];
        for (who, row) in s.data["subjects"].as_object_mut().ok_or(InvalidRequest)? {
            if let Some(turn) = row["rolled"].as_u64() {
                if turn < u64::from(now) {
                    check(!active)?;
                    row["rolled"] = Value::Null;
                    row["turn_rule"] = Value::Null;
                }
            }
            if row["due"].as_u64().is_some_and(|d| d < u64::from(now)) {
                if next {
                    check(!active || (row["due"] == prior && who == previous_owner))?;
                    finished.push(who.clone());
                } else {
                    check(!active)?;
                    row["due"] = Value::Null;
                    row["direction"] = Value::Null;
                }
            }
        }
        for who in finished {
            remove(s, &who)?;
        }
    }
    Ok(())
}
