//! Bind eligible subjects. The same observations feed all source contributions.
use super::*;
mod rolls;
mod spend;
pub(super) use rolls::resolve;
pub(super) use spend::{allow, perform, speed};

pub(super) fn strike(
    sources: &Sources,
    actors: &Value,
    who: &str,
    test: &Value,
    spec: &Value,
) -> Result<(Value, bool, bool)> {
    let target = key(&test["target"])?;
    let mut roll = resolve(sources, actors, who, test)?;
    roll["success"] = json!(
        roll["total"].as_i64().ok_or(InvalidRequest)? >= i64::from(num(&actors[target]["ac"])?)
    );
    let (landed, crit) = resolve_face(spec, &mut roll)?;
    Ok((roll, landed, crit))
}

fn rules<'a>(s: &'a Origin) -> impl Iterator<Item = &'a Value> {
    s.terms["context"]["rules"].as_array().into_iter().flatten()
}
fn owns(s: &Origin, kind: &str) -> bool {
    rules(s).any(|x| x["kind"] == kind)
}
fn active(s: &Origin, who: &str) -> bool {
    s.effective() && s.terms["context"].is_object() && s.data["grants"][who]["inside"] == true
}

// Identical grants do not stack. Removing one leaves the other source intact.
fn terms<'a>(sources: &'a Sources, who: &str) -> Vec<&'a Value> {
    let mut seen = Set::new();
    let mut out = Vec::new();
    for s in sources.values().filter(|s| active(s, who)) {
        if seen.insert(std::ptr::from_ref(s.terms)) {
            out.extend(rules(s));
        }
    }
    out
}
fn exhausted(sources: &Sources, who: &str) -> bool {
    sources.values().any(|s| {
        !s.live
            && owns(s, "after")
            && s.data["grants"][who].is_object()
            && s.data["grants"][who]["recovered"] != true
    })
}
pub(super) fn bind(s: &mut Origin, x: &Value, actors: &Value) -> Result<()> {
    let Some(spec) = s.terms.get("context") else {
        return Ok(());
    };
    let t = &spec["select"];
    let scope = key(&t["scope"])?;
    let mut data = json!({"grants":{}});
    if t["save"].is_string() {
        let dc = num(x
            .get("dc")
            .filter(|_| x.get("grant").is_none())
            .unwrap_or(&x["grant"]["dc"]))?;
        check(dc > 0)?;
        data["dc"] = json!(dc);
    }
    if matches!(scope, "self" | "chosen_emanation") {
        data["grants"][s.caster] = json!({"inside":true});
    }
    if scope != "self" {
        let rows = list(&x["recipients"])?;
        check(!rows.is_empty() || scope == "chosen_emanation")?;
        if t["limit"].is_number() {
            let mut limit = num(&t["limit"])?;
            if let Some(extra) = t.get("extra") {
                limit = limit
                    .checked_add(
                        (s.level - num(&t["base"])?)
                            .checked_mul(num(extra)?)
                            .ok_or(InvalidRequest)?,
                    )
                    .ok_or(InvalidRequest)?;
            }
            check(rows.len() <= limit as usize)?;
        }
        if matches!(scope, "chosen_cube" | "all_in_sphere") {
            check(num(&x["center_feet"])? <= num(&t["range"])?)?;
            if scope == "all_in_sphere" {
                check(x["complete"] == true)?;
            } else {
                check(x["cube"] == t["cube"])?;
            }
        }
        let mut seen = Set::new();
        for row in rows {
            let who = key(&row["actor"])?;
            let actor = &actors[who];
            check(
                actor["state"]["target"] == who
                    && actor["actor"]["scope"] != "object"
                    && seen.insert(who)
                    && data["grants"].get(who).is_none(),
            )?;
            for gate in ["visible", "touch", "willing"] {
                check(t[gate] != true || row[gate] == true)?;
            }
            if t["unarmored_target"] == true {
                check(actor["armored"] == false)?;
            }
            match scope {
                "all_in_sphere" | "chosen_emanation" => {
                    check(num(&row["feet"])? <= num(&t["radius"])?)?
                }
                "chosen_cube" => check(row["inside"] == true)?,
                _ if t["touch"] != true => check(num(&row["feet"])? <= num(&t["range"])?)?,
                _ => (),
            }
            if t["creature"].is_string() && key(&actor["type"])? != t["creature"] {
                check(row.get("save").is_none())?;
                continue;
            }
            if t["auto_fighting"] == true && flag(&row["fighting"])? {
                check(row.get("save").is_none())?;
                continue;
            }
            let mut state = json!({"inside":true});
            if owns(s, "choice") {
                let choice = key(&row["choice"])?;
                if choice == "attitude" {
                    let enemies = list(&row["enemies"])?;
                    check(!enemies.is_empty())?;
                    for id in enemies {
                        check(
                            actors[key(id)?].is_object() && list(&actor["hostile"])?.contains(id),
                        )?;
                    }
                    state["enemies"] = row["enemies"].clone();
                } else {
                    check(choice == "immunity")?;
                }
                state["choice"] = json!(choice);
            }
            data["grants"][who] = state;
        }
    }
    s.data = data;
    Ok(())
}
pub(super) fn attach(sources: &mut Sources, x: &Value) -> Result<()> {
    let id = key(&x["cast"])?;
    let s = &sources[id];
    if s.terms.get("context").is_none() {
        return Ok(());
    }
    let t = &s.terms["context"]["select"];
    if t["save"].is_string() {
        let mut passed = Vec::new();
        for row in list(&x["recipients"])? {
            let who = key(&row["actor"])?;
            if s.data["grants"].get(who).is_none() {
                continue;
            }
            if rolls::passes(sources, s, who, row)? {
                passed.push(who);
            }
        }
        let s = sources.get_mut(id).ok_or(InvalidRequest)?;
        for who in passed {
            s.data["grants"]
                .as_object_mut()
                .ok_or(InvalidRequest)?
                .remove(who);
        }
    }
    Ok(())
}

pub(super) fn applies(e: &Value, s: &Origin) -> bool {
    matches!(
        e["kind"].as_str(),
        Some(
            "perform"
                | "test"
                | "derive"
                | "protection"
                | "attitude"
                | "aura_membership"
                | "attitude_break"
                | "truth"
                | "tracks"
                | "slip_free"
                | "recover"
        )
    ) || (s.terms["context"].is_object()
        && matches!(
            e["kind"].as_str(),
            Some("turn_end" | "recast" | "don_armor")
        ))
}
pub(super) fn observe(
    sources: &mut Sources,
    e: &Value,
    actors: &Value,
    spent: &mut query::Spent,
    travel: &mut movement::Budget,
) -> Result<Value> {
    let who = key(&e["actor"])?;
    check(actors[who].is_object())?;
    let id = key(&e["source"])?;
    let s = &sources[id];
    let t = &s.terms["context"]["select"];
    let kind = key(&e["kind"])?;
    let mods = terms(sources, who);
    match kind {
        "perform" => spend::perform(sources, e, spent),
        "test" => rolls::resolve(sources, actors, who, e),
        "derive" => spend::derive(sources, e, who),
        "protection" => {
            key(&e["against"])?;
            let mut immune = false;
            let mut suppressed = false;
            for source in sources.values().filter(|s| active(s, who)) {
                for rule in rules(source) {
                    match key(&rule["kind"])? {
                        "choice"
                            if source.data["grants"][who]["choice"] == "immunity"
                                && list(&rule["conditions"])?.contains(&e["against"]) =>
                        {
                            immune = true;
                            suppressed = true;
                        }
                        "immunity" if list(&rule["effects"])?.contains(&e["against"]) => {
                            immune = true
                        }
                        "mobility"
                            if list(&rule["immune"])?.contains(&e["against"])
                                && flag(&e["magical"])? =>
                        {
                            immune = true
                        }
                        _ => (),
                    }
                }
            }
            Ok(json!({"immune":immune,"suppress_existing":suppressed}))
        }
        "truth" => Ok(
            json!({"truthful":if flag(&e["magical"])? && mods.iter().any(|r|r["kind"]=="truth"){true}else{flag(&e["actual"])?}}),
        ),
        "tracks" => Ok(json!({"leaves":!mods.iter().any(|r|r["cost"]=="tracks")})),
        "slip_free" => {
            let r = mods
                .iter()
                .find(|r| r["kind"] == "mobility")
                .ok_or(InvalidRequest)?;
            check(
                e["actor"] == e["owner"] && e["magical"] == false && e["restrained_by"].is_string(),
            )?;
            Ok(
                json!({"escaped":true,"left":travel.take(e,who,num(&r["escape"])?,speed(sources,who,num(&e["speed"])?)?)?}),
            )
        }
        "attitude" => {
            let target = key(&e["toward"])?;
            check(actors[target].is_object())?;
            let shifted = sources.values().any(|s| {
                active(s, who)
                    && s.data["grants"][who]["enemies"]
                        .as_array()
                        .is_some_and(|a| a.contains(&e["toward"]))
            });
            Ok(json!({"indifferent":shifted}))
        }
        "attitude_break" => {
            check(
                s.live
                    && s.data["grants"][who]["choice"] == "attitude"
                    && rules(s).any(|r| {
                        r["events"]
                            .as_array()
                            .is_some_and(|v| v.contains(&e["reason"]))
                    }),
            )?;
            sources.get_mut(id).ok_or(InvalidRequest)?.data["grants"]
                .as_object_mut()
                .ok_or(InvalidRequest)?
                .remove(who);
            Ok(json!({"released":true}))
        }
        "aura_membership" => {
            check(
                s.live
                    && t["scope"] == "chosen_emanation"
                    && who != s.caster
                    && s.data["grants"][who].is_object(),
            )?;
            let inside = num(&e["feet"])? <= num(&t["radius"])?;
            sources.get_mut(id).ok_or(InvalidRequest)?.data["grants"][who]["inside"] =
                json!(inside);
            Ok(json!({"inside":inside}))
        }
        "turn_end" => {
            check(
                active(s, who)
                    && e["owner"] == who
                    && t["retry"] == true
                    && s.data["grants"][who]["last_retry"] != e["turn"],
            )?;
            let released = rolls::passes(sources, s, who, e)?;
            let s = sources.get_mut(id).ok_or(InvalidRequest)?;
            if released {
                s.data["grants"]
                    .as_object_mut()
                    .ok_or(InvalidRequest)?
                    .remove(who);
            } else {
                s.data["grants"][who]["last_retry"] = e["turn"].clone();
            }
            Ok(json!({"released":released}))
        }
        "recover" => {
            check(
                !s.live
                    && owns(s, "after")
                    && e["owner"] == who
                    && s.data["grants"][who].is_object()
                    && e["next_turn_end"] == true
                    && s.data["grants"][who]["recovered"] != true,
            )?;
            sources.get_mut(id).ok_or(InvalidRequest)?.data["grants"][who]["recovered"] =
                json!(true);
            Ok(json!({"recovered":true}))
        }
        "recast" | "don_armor" => {
            check(
                s.live
                    && rules(s).any(|r| r["event"] == kind)
                    && if kind == "recast" {
                        who == s.caster
                    } else {
                        s.data["grants"][who].is_object()
                    },
            )?;
            sources.get_mut(id).ok_or(InvalidRequest)?.live = false;
            Ok(json!({"active":false}))
        }
        _ => Err(InvalidRequest),
    }
}

pub(super) fn advance(sources: &Sources, now: u32, prior: u32, owner: &str) -> Result<()> {
    if now > prior {
        for s in sources
            .values()
            .filter(|s| active(s, owner) && s.terms["context"]["select"]["retry"] == true)
        {
            check(s.data["grants"][owner]["last_retry"] == prior)?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrictive_grant_gates_cost_and_turn_departure() {
        let p = json!({"level":2,"held":[],"concentration":true,"ports":{"subscriptions":{"context":{
            "select":{"scope":"single","save":"Wisdom","retry":true,"range":30,"limit":1},
            "rules":[{"kind":"deny","cost":"Reaction"}]
        }}}});
        let roll = json!({"ability":"Wisdom","advantage":false,"disadvantage":false,"faces":[5],"modifier":0});
        let mut q = json!({"cast":"first","slot":2,"caster":"c","actors":{"c":{},"a":{"state":{"target":"a"}}},"turn":0,"start":0,"grant":{"dc":13},
            "recipients":[{"actor":"a","feet":20,"save":roll}],"events":[
            {"kind":"perform","action":"Reaction","id":"first","actor":"a","owner":"a","source":"first","turn":1,"tick":1},
            {"kind":"turn_end","save":roll,"id":"last","actor":"a","owner":"a","source":"first","turn":1,"tick":1},
            {"kind":"elapse","id":"next","owner":"c","source":"first","turn":2,"tick":1}]});
        let run = |q: &Value| {
            super::super::resolve(&Value::Null, &p, q, events::Cursor::new(0), 10, None)
        };
        let answer = run(&q).unwrap();
        assert_eq!(answer["trace"][0]["allowed"], false);
        assert_eq!(answer["trace"][1]["released"], false);
        q["events"].as_array_mut().unwrap().remove(1);
        assert!(run(&q).is_err());
    }
}
