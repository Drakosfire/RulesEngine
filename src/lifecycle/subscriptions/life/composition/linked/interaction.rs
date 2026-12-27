//! Independent active sources contribute permissions to one observation.
//! Terms come only from the pinned batch, never from a submitted event.
use super::*;
use std::collections::BTreeMap;
mod appearance;
mod boundary;
mod communication;
mod context;
mod control;
mod enclosure;
mod entity;
mod movement;
pub(in super::super) mod offer;
mod query;

pub(super) fn applies(t: &Value) -> bool {
    t.get("constraint").is_some()
        || t["creation"].is_object()
        || t["enclosure"].is_object()
        || t["context"].is_object()
        || movement::applies(t)
        || communication::applies(t)
        || t.get("appearance").is_some()
        || t.get("report").is_some()
        || t.get("boundary").is_some()
        || t.get("query").is_some()
        || t.get("protection").is_some()
}

struct Origin<'a> {
    id: &'a str,
    caster: &'a str,
    terms: &'a Value,
    expiry: u32,
    level: u32,
    live: bool,
    muted: Set<String>,
    learned: Set<String>,
    link_blocks: Set<String>,
    permanent: bool,
    data: Value,
}

impl Origin<'_> {
    fn effective(&self) -> bool {
        self.live && self.muted.is_empty()
    }

    fn change(&mut self, e: &Value) -> Result<Value> {
        check(self.live)?;
        match key(&e["kind"])? {
            "suppress" | "restore" => {
                let by = key(&e["by"])?;
                check(by != self.id)?;
                check(if e["kind"] == "suppress" {
                    self.muted.insert(by.into())
                } else {
                    self.muted.remove(by)
                })?;
            }
            "focus_lost" => {
                check(e["actor"] == self.caster && self.data["focus"] == true)?;
                self.live = false;
            }
            "end" => self.live = false,
            _ => return self.boundary_change(e),
        }
        Ok(json!({"effective":self.effective()}))
    }
}

type Sources<'a> = BTreeMap<&'a str, Origin<'a>>;

fn bind<'a>(p: &'a Value, input: &'a Value, expiry: u32, actors: &Value) -> Result<Origin<'a>> {
    let id = key(&input["cast"])?;
    let caster = key(&input["caster"])?;
    let terms = &p["ports"]["subscriptions"];
    let slot = num(&input["slot"])?;
    let base = num(&p["level"])?;
    check(
        applies(terms)
            && list(&p["held"])?.is_empty()
            && actors[caster].is_object()
            && slot <= 9
            && (if slot == 0 {
                base == 0 || p["activation"]["ritual"].is_object()
            } else {
                base > 0 && slot >= base
            }),
    )?;
    let mut origin = Origin {
        id,
        caster,
        terms,
        expiry,
        level: slot.max(base),
        live: true,
        muted: Set::new(),
        learned: Set::new(),
        link_blocks: Set::new(),
        permanent: false,
        data: json!({}),
    };
    if terms.get("boundary").is_some() {
        origin.place(input, actors, base)?;
    }
    query::bind(&mut origin, input, actors)?;
    appearance::bind(&mut origin, input, actors)?;
    communication::bind(&mut origin, input, actors)?;
    movement::bind(&mut origin, input, actors, base)?;
    context::bind(&mut origin, input, actors)?;
    enclosure::bind(&mut origin, input, actors, base)?;
    if (terms["creation"].is_object()
        || terms["enclosure"].is_object()
        || terms["context"].is_object()
        || movement::applies(terms)
        || terms.get("constraint").is_some())
        && p["concentration"] == true
    {
        origin.data["focus"] = json!(true);
    }
    Ok(origin)
}

pub(super) fn resolve(
    programs: &Value,
    p: &Value,
    q: &Value,
    mut cursor: events::Cursor,
    expiry: u32,
    frame: Option<(&Life, &Policy)>,
) -> Result<Value> {
    let mut actors = q["actors"].clone();
    let mut primary = bind(p, q, expiry, &actors)?;
    entity::bind(&mut primary, q, &mut actors)?;
    let id = primary.id;
    let required = primary.terms.get("immediate").cloned();
    let instant = primary.terms["query"]["instant"] == true || required.is_some();

    let mut sources = Sources::from([(id, primary)]);
    let mut turn = num(&q["turn"])?;
    let mut owner = key(&q["caster"])?;
    if let Some(others) = q.get("sources") {
        for other in list(others)? {
            let rule = programs.get(key(&other["action"])?).ok_or(InvalidRequest)?;
            let began = num(&other["start"])?;
            let until = began
                .checked_add(
                    if let Some(age) = rule["ports"]["subscriptions"]["creation"].get("authority") {
                        num(age)?
                    } else if rule["ports"]["subscriptions"]["constraint"]["next_turn"].is_object()
                    {
                        u32::MAX - began
                    } else {
                        num(&rule["duration"]["rounds"])?
                    },
                )
                .ok_or(InvalidRequest)?;
            check(began <= num(&q["start"])? && other["revision"] == q["revision"])?;
            let mut field = bind(rule, other, until, &actors)?;
            entity::bind(&mut field, other, &mut actors)?;
            check(
                (field.permanent || num(&q["start"])? < field.expiry)
                    && field.live
                    && sources.insert(field.id, field).is_none(),
            )?;
        }
    }
    if let Some(others) = q.get("sources") {
        for other in list(others)? {
            context::attach(&mut sources, other)?;
            control::attach(&mut sources, other, &actors, false)?;
        }
    }
    context::attach(&mut sources, q)?;
    control::attach(&mut sources, q, &actors, true)?;
    entity::sync(&sources, &mut actors)?;
    let initial = sources[id].data.clone();
    let expiry = sources[id].expiry;
    let mut spent = Set::new();
    if instant {
        let events = list(&q["events"])?;
        check(
            events.len() == 1
                && events[0]["kind"] == required.unwrap_or(json!("query"))
                && events[0]["source"] == id
                && events[0]["tick"] == q["start"],
        )?;
    }
    let mut travel = movement::Budget::init(&sources)?;
    let mut trace = Vec::new();
    for e in list(&q["events"])? {
        let tick = cursor.observe(e)?;
        let at = num(&e["turn"])?;
        let next = key(&e["owner"])?;
        check(actors[next].is_object() && (at > turn || (at == turn && owner == next)))?;
        let previous = (turn, owner);
        turn = at;
        owner = next;
        let before = sources
            .values()
            .filter(|s| s.effective() && movement::applies(s.terms))
            .map(|s| s.id.to_owned())
            .collect();
        for field in sources.values_mut() {
            field.live &= field.permanent || tick < field.expiry || (instant && field.id == id);
        }
        entity::sync(&sources, &mut actors)?;
        context::advance(&sources, at, previous.0, previous.1)?;
        control::advance(&mut sources, at, previous.0, previous.1)?;
        let src = key(&e["source"])?;
        check(sources.contains_key(src))?;
        let mut outcome =
            if !control::permits(&sources, e)? || !context::allow(&sources, e, &spent)? {
                json!({"allowed":false})
            } else {
                match key(&e["kind"])? {
                    _ if entity::handles(e) => {
                        entity::observe(&mut sources, e, &mut actors, &mut spent, frame)?
                    }
                    _ if context::applies(e, &sources[src]) => {
                        context::observe(&mut sources, e, &actors, &mut spent, &mut travel)?
                    }
                    "decide" | "permission" => control::decide(&mut sources, e, &actors)?,
                    "mute_link" | "unmute_link" | "order" | "delegate" | "direct" | "completed"
                    | "harm" | "turn_end" | "moved" | "breach" | "remedy" => {
                        let (life, policy) = frame.ok_or(InvalidRequest)?;
                        control::change(
                            &mut sources,
                            e,
                            &mut spent,
                            &movement::Context { life, policy, q },
                        )?
                    }
                    "relocate" | "reaction_move" => {
                        let (life, policy) = frame.ok_or(InvalidRequest)?;
                        movement::instant(&movement::Context { life, policy, q }, &sources, e)?
                    }
                    "travel_step" | "dash" | "leap" | "displace" | "respire" | "submerge"
                    | "traverse" | "escape" => {
                        movement::step(&mut sources, e, &actors, &mut spent, &mut travel)?
                    }
                    "deliver" | "reply" | "ask" | "notice" | "understand" => {
                        communication::resolve(&mut sources, e, &actors)?
                    }
                    "query" | "inspect" => query::resolve(&sources, e, &actors, &mut spent)?,
                    "move_sensor" => query::relocate(&mut sources, e, &mut spent)?,
                    "perceive" | "study" | "contact" | "move_image" | "sound" => {
                        appearance::observe(&mut sources, e, &actors, &mut spent)?
                    }
                    "recast" if sources[src].terms["appearance"]["recast"] == true => {
                        let o = sources.get_mut(src).ok_or(InvalidRequest)?;
                        check(e["actor"] == o.caster && o.live)?;
                        o.live = false;
                        json!({"active":false})
                    }
                    "attempt" | "occurred" => boundary::resolve(&mut sources, e, &actors)?,
                    "dispel" => enclosure::dispel(sources.get_mut(src).ok_or(InvalidRequest)?, e)?,
                    "elapse" => json!({"effective":sources[src].effective()}),
                    _ => sources.get_mut(src).ok_or(InvalidRequest)?.change(e)?,
                }
            };
        movement::release(&sources, &before, e, &mut outcome)?;
        entity::sync(&sources, &mut actors)?;
        trace.push(outcome);
    }
    if instant {
        sources.get_mut(id).ok_or(InvalidRequest)?.live = false;
    }
    let states: BTreeMap<_, _> = sources
        .values()
        .map(|s| {
            (
                s.id,
                json!({"active":s.live,"effective":s.effective(),"expiry":(!s.permanent).then_some(s.expiry),"state":s.data}),
            )
        })
        .collect();
    let mut answer = json!({"source":id,"active":sources[id].live,"initial":initial,"expiry":(!sources[id].permanent).then_some(expiry),"sources":states,"trace":trace});
    if sources.values().any(|s| s.terms["creation"].is_object()) {
        answer["actors"] = actors;
    }
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simultaneous_sources_keep_independent_lifetimes() {
        let p = json!({"level":1,"held":[],"duration":{"rounds":4},"ports":{"subscriptions":{"boundary":{
            "filters":[{"channels":["physical"],"scope":"crossing"}],"range":0,"radius":5,"mobile":false
        }}}});
        let programs = json!({"a":p});
        let stored = json!({"action":"a","revision":1,"start":0,"cast":"second","slot":1,"caster":"c","placement":{"distance":0}});
        let route = json!({"from":false,"to":true,"crosses":true});
        let event = json!({"kind":"attempt","owner":"c","turn":0,"tick":2,"channel":"physical","subject":"c","paths":{"first":route,"second":route},"source":"first"});
        let mut q = json!({"actors":{"c":{}},"turn":0,"start":2,"caster":"c","cast":"first","revision":1,"slot":1,"placement":{"distance":0},"sources":[stored],"events":[event,event]});
        q["events"][0]["id"] = json!("a");
        q["events"][1]["id"] = json!("b");
        q["events"][1]["tick"] = json!(4);
        let run = |q: &Value| resolve(&programs, &p, q, events::Cursor::new(2), 6, None);
        let v = run(&q).unwrap();
        assert_eq!(v["trace"][0]["denied_by"], json!(["first", "second"]));
        assert_eq!(v["trace"][1]["denied_by"], json!(["first"]));
        q["events"][0]["paths"]["second"] = Value::Null;
        assert!(run(&q).is_err());
    }
}
