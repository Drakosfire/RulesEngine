//! Nonspell offers are capabilities on the common action program.
use super::*;
mod payment;

pub(in super::super::super) fn execute(pin: &str, id: &str, p: &Value, q: &Value) -> Result<Value> {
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
    let state = payment::reserve(t, q)?;
    let mut request = q.clone();
    request
        .as_object_mut()
        .ok_or(InvalidRequest)?
        .remove("response");
    let context = hash(&json!([pin, request]));
    check(q.get("response").is_none())?;
    Ok(json!({"status":"quote","context":context,"cost":t["cost"],"reserved":state}))
}
