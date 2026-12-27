//! Project a private delivery or bounded answer from host-attested facts.
//! No prompt, world lookup, recipient inbox or interpreter is stored here.
use super::*;

pub(super) fn applies(t: &Value) -> bool {
    ["route", "literal", "signal", "inquiry"]
        .iter()
        .any(|k| t.get(k).is_some())
}

pub(super) fn bind(s: &mut Origin, q: &Value, actors: &Value) -> Result<()> {
    let r = &s.terms["route"];
    if let Some(n) = r.get("group") {
        let mut seen = Set::new();
        let mut eligible = Vec::new();
        let chosen = list(&q["participants"])?;
        check(!chosen.is_empty() && chosen.len() <= num(n)? as usize)?;
        for t in chosen {
            let who = key(&t["id"])?;
            check(
                seen.insert(who)
                    && actors[who].is_object()
                    && t["willing"] == true
                    && num(&t["feet"])? <= num(&r["range"])?,
            )?;
            if flag(&actors[who]["language"])? {
                eligible.push(who);
            }
        }
        s.data = json!({"participants":eligible});
    }
    if r["pair"] == true {
        let t = key(&q["target"])?;
        check(actors[t].is_object())?;
        s.data = json!({"peer":t,"sent":false,"answered":false});
    }
    if let Some(rule) = s.terms.get("signal") {
        let setup = &q["watch"];
        check(
            list(&rule["targets"])?.contains(&setup["form"])
                && num(&setup["feet"])? <= num(&rule["range"])?
                && matches!(key(&setup["mode"])?, "mental" | "audible"),
        )?;
        if setup["form"] == "cube" {
            check((1..=num(&rule["edge"])?).contains(&num(&setup["edge"])?))?;
        }
        let exceptions = list(&setup["except"])?;
        for who in exceptions {
            key(who)?;
        }
        s.data = json!({"watch":key(&setup["id"])?,"mode":setup["mode"],"except":exceptions});
    }
    if let Some(rule) = s.terms.get("inquiry") {
        if let Some(gp) = rule.get("focus_gp") {
            let f = &q["material"];
            check(
                f["owner"] == s.caster
                    && f["revision"] == q["revision"]
                    && f["eligible"] == true
                    && num(&f["gp"])? >= num(gp)?,
            )?;
            key(&f["id"])?;
        }
        let prior = num(&q["prior_since_rest"])?;
        let risk = prior.saturating_mul(num(&rule["repeat"])?).min(100);
        let silent = if risk > 0 {
            percent(&q["repeat_roll"])? <= risk
        } else {
            check(q.get("repeat_roll").is_none())?;
            false
        };
        s.data = json!({"remaining":rule["questions"],"silent":silent,"casts_since_rest":prior.checked_add(1).ok_or(InvalidRequest)?});
    }
    Ok(())
}

fn percent(v: &Value) -> Result<u32> {
    let n = num(v)?;
    check((1..=100).contains(&n))?;
    Ok(n)
}

fn inquiry(s: &mut Origin, e: &Value) -> Result<Value> {
    let rule = &s.terms["inquiry"];
    check(e["actor"] == s.caster && rule.is_object())?;
    let n = num(&s.data["remaining"])?
        .checked_sub(1)
        .ok_or(InvalidRequest)?;
    s.data["remaining"] = json!(n);
    if let Some(max) = rule.get("minutes") {
        check(num(&e["horizon_minutes"])? <= num(max)? && e["specific"] == true)?;
    }
    if rule["yes_no"] == true {
        check(e["yes_no"] == true)?;
    }
    if s.data["silent"] == true {
        return Ok(json!({"answer":null}));
    }
    // The host adjudicates truth and wording, never a disclosure policy.
    let reply = &e["approved"];
    check(reply["audience"] == s.caster)?;
    let value = key(&reply["value"])?;
    if let Some(options) = rule.get("choices") {
        check(list(options)?.contains(&reply["value"]))?;
    } else if rule["yes_no"] == true {
        if !flag(&reply["known"])? {
            return Ok(json!({"answer":"unclear"}));
        }
        check(
            reply["truthful"] == true
                && (matches!(value, "yes" | "no") || reply["short_exception"] == true),
        )?;
    } else {
        check(reply["truthful"] == true)?;
    }
    Ok(json!({"answer":value}))
}

fn announce(s: &Origin, e: &Value) -> Result<Value> {
    let rule = &s.terms["signal"];
    check(e["watch"] == s.data["watch"] && list(&rule["events"])?.contains(&e["event"]))?;
    if list(&s.data["except"])?.contains(&e["actor"]) {
        return Ok(json!({"alert":false}));
    }
    if s.data["mode"] == "mental" {
        if num(&e["caster_feet"])? > num(&rule["mental"])? {
            return Ok(json!({"alert":false}));
        }
        return Ok(json!({"to":s.caster,"wake":flag(&e["asleep"])?}));
    }
    Ok(json!({"sound":"bell","feet":rule["audible"],"seconds":rule["seconds"]}))
}

pub(super) fn understood(s: &Origin, who: &str, mode: &Value, other: &Value) -> bool {
    if !s.effective() || who != s.caster {
        return false;
    }
    if s.terms["understanding"] == "species" && mode == "heard" {
        return !other["type"].is_null() && s.terms["route"]["category"] == other["type"];
    }
    s.terms["literal"]["modes"]
        .as_array()
        .is_some_and(|v| v.contains(mode))
}

pub(super) fn resolve(sources: &mut Sources, e: &Value, actors: &Value) -> Result<Value> {
    let src = key(&e["source"])?;
    let actor = key(&e["actor"])?;
    check(actors[actor].is_object())?;
    let s = &sources[src];
    check(applies(s.terms))?;
    if !s.effective() {
        return Ok(json!({"available":false}));
    }
    match key(&e["kind"])? {
        "ask" => return inquiry(sources.get_mut(src).ok_or(InvalidRequest)?, e),
        "notice" => return announce(s, e),
        "understand" => {
            let v = &s.terms["literal"];
            let mode = &e["mode"];
            check(actor == s.caster && v.is_object() && list(&v["modes"])?.contains(mode))?;
            let written = mode == "seen_written";
            let allowed = flag(&e["perceived"])?
                && (!written || flag(&e["touch"])?)
                && !flag(&e["symbol"])?
                && !flag(&e["secret"])?;
            return Ok(
                json!({"literal":allowed,"minutes_per_page":(written&&allowed).then_some(&v["minutes"])}),
            );
        }
        "deliver" | "reply" => (),
        _ => return Err(InvalidRequest),
    }
    let r = &s.terms["route"];
    let to = key(&e["to"])?;
    check(actors[to].is_object() && r.is_object())?;
    let reply = e["kind"] == "reply";
    let blocked = || Ok(json!({"delivered":false}));
    if let Some(n) = r.get("words") {
        check(
            !reply
                && actor == s.caster
                && (e["met"] == true || e["described_by_acquaintance"] == true)
                && num(&e["words"])? <= num(n)?,
        )?;
        if num(&e["blocked_ticks_left"])? > 0 {
            return Ok(json!({"delivered":false,"known":"blocked"}));
        }
        if !flag(&e["same_plane"])? && percent(&e["plane_roll"])? <= num(&r["failure"])? {
            return Ok(json!({"delivered":false,"known":"failed"}));
        }
    }
    if !boundary::denied(sources, e, actors, "effect", Some(s.level))?.is_empty() {
        return blocked();
    }
    if r.get("category").is_some() {
        check(!reply && (actor == s.caster || to == s.caster))?;
        let peer = if actor == s.caster { to } else { actor };
        key(&actors[peer]["type"])?;
        if !understood(s, s.caster, &json!("heard"), &actors[peer]) || !flag(&e["audible"])? {
            return blocked();
        }
        return Ok(
            json!({"to":to,"delivered":true,"understood":true,"influence":r["influence"],"topics":r["topics"],"recall_hours":r["recall_hours"]}),
        );
    }
    if r.get("group").is_some() {
        let members = list(&s.data["participants"])?;
        check(!reply && actor != to)?;
        if !members.contains(&e["actor"]) || !members.contains(&e["to"]) || !flag(&e["same_plane"])?
        {
            return blocked();
        }
    }
    if r["pair"] == true {
        let peer = key(&s.data["peer"])?;
        if reply {
            check(
                actor == peer
                    && to == s.caster
                    && s.data["sent"] == true
                    && s.data["answered"] == false,
            )?;
        } else {
            check(
                actor == s.caster
                    && to == peer
                    && s.data["sent"] == false
                    && num(&e["feet"])? <= num(&r["range"])?,
            )?;
        }
        let obstruction = query::obstructed(&r["barrier"], e)?;
        let solid = !list(&e["layers"])?.is_empty();
        if obstruction
            || flag(&e["silence"])?
            || (solid && !reply && !(flag(&e["familiar"])? && flag(&e["known_beyond"])?))
        {
            return blocked();
        }
        let marker = if reply { "answered" } else { "sent" };
        sources.get_mut(src).ok_or(InvalidRequest)?.data[marker] = json!(true);
        return Ok(json!({"delivered":true,"to":to,"medium":"whisper"}));
    }
    let mut result = json!({"delivered":true,"to":to,"medium":r["medium"],"understood":s.terms["understanding"]=="meaning"});
    if let Some(n) = r.get("words") {
        result["recognized"] = json!(flag(&e["known"])?);
        if let Some(answer) = e.get("reply_words") {
            check(num(answer)? <= num(n)?)?;
            result["reply_to"] = json!(actor);
        }
        if flag(&e["block_again"])? {
            result["block_hours"] = r["block_hours"].clone();
        }
    }
    Ok(result)
}
