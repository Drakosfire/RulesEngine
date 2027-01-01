//! Nonspell offers are capabilities on the common action program.
use super::*;
mod equipment;
mod payment;
mod profile;
pub(in super::super::super) use profile::posture;
pub(in super::super::super) mod sequence;
mod strike;
mod window;

pub(in super::super::super) fn execute(
    frame: (&Life, &Policy),
    pin: &str,
    id: &str,
    p: &Value,
    q: &Value,
    programs: &Value,
) -> Result<Value> {
    let ports = &p["ports"];
    let t = &ports["offer"];
    let owner = key(&q["owner"])?;
    let a = &q["actors"][owner];
    let event = key(&q["event"])?;
    check(
        ports.as_object().is_some_and(|m| m.len() == 1)
            && t.is_object()
            && list(&p["held"])?.is_empty()
            && a["state"]["target"] == owner
            && a["actor"]["dead"] != true
            && num(&a["state"]["hp"])? > 0
            && num(&q["revision"])? > 0
            && q["revision"] == q["expected"]
            && q["ledger"]["revision"] == q["revision"]
            && q["ledger"]["cursor"] == q["cursor"]
            && num(&q["cursor"])? >= num(&q["turn"])?
            && list(&q["ledger"]["resolved"])?.iter().all(|x| x != event)
            && q["grant"]["actor"] == owner
            && q["grant"]["action"] == id
            && q["grant"]["revision"] == q["revision"]
            && q["grant"]["eligible"] == true
            && q.get("slot").is_none(),
    )?;

    if t.get("sequence").is_some() {
        return sequence::execute(frame, pin, t, q, programs);
    }
    if t.get("profile").is_some() {
        return profile::execute(frame, pin, t, q, id, programs);
    }
    let sources = window::observed(programs, q)?;
    if t["action"] == "Attack" {
        check(q["recipient"] == owner && q.get("response").is_none())?;
        let mut ledger = window::close(q, q["ledger"].clone(), false)?;
        let outcome = equipment::resolve(frame, t, q, &mut ledger, &sources, programs, false)?;
        return Ok(json!({"status":"settled","ledger":ledger,"strike":outcome}));
    }
    let available = window::ready(t, q, &sources)?;
    let state = payment::reserve(t, q)?;
    let mut request = q.clone();
    request
        .as_object_mut()
        .ok_or(InvalidRequest)?
        .remove("response");
    let context = hash(&json!([pin, request]));
    let Some(reply) = q.get("response") else {
        return Ok(
            json!({"status":"ask","context":context,"available":available,"recipient":q["recipient"],"cost":t["cost"],"attacks":t["attacks"]}),
        );
    };
    check(
        reply["context"] == context && reply["actor"] == q["recipient"] && reply["event"] == event,
    )?;
    let accepted = flag(&reply["accept"])?;
    check(!accepted || available)?;
    let mut ledger = window::close(q, state, accepted)?;
    let resume = json!({"owner":owner,"turn":q["turn"]});
    if !accepted {
        check(reply.get("strike").is_none())?;
        return Ok(json!({"status":"settled","accepted":false,"resume":resume,"ledger":ledger}));
    }
    let outcome = if t["loadout"] == true {
        equipment::resolve(frame, t, q, &mut ledger, &sources, programs, false)?
    } else {
        strike::apply(frame, t, q, &mut ledger, &sources, false)?
    };
    Ok(json!({"status":"settled","accepted":true,"resume":resume,"ledger":ledger,"strike":outcome}))
}

pub(in super::super::super) fn probe(
    frame: (&Life, &Policy),
    t: &Value,
    q: &Value,
    programs: &Value,
) -> Result<Value> {
    equipment::resolve(
        frame,
        t,
        q,
        &mut q["ledger"].clone(),
        &Sources::new(),
        programs,
        true,
    )
}
