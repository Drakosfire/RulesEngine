//! The recipient owns selection and rolls. Paid dice apply to this strike only.
use super::*;

fn dice(row: &Value, spec: &Value, repeat: u32) -> Result<u32> {
    let n = num(&spec["dice"])?
        .checked_mul(repeat)
        .ok_or(InvalidRequest)?;
    pool(row, n, num(&spec["sides"])?)
}

fn precision(
    t: &Value,
    q: &Value,
    ledger: &mut Value,
    weapon: &Value,
    roll: &Value,
    target: &str,
    faces: &Value,
    repeat: u32,
) -> Result<u32> {
    let who = key(&q["recipient"])?;
    let a = &q["actors"][who];
    let extra = &t["optional"];
    check(
        a["rider"] == true
            && q["actors"][target]["actor"]["scope"] != "object"
            && list(&weapon["traits"])?
                .iter()
                .any(|s| extra["traits"].as_array().is_some_and(|v| v.contains(s))),
    )?;
    let last = num(&ledger["turn_use"][who])?;
    check(last < num(&q["turn"])?)?;
    if roll["mode"] != "advantage" {
        let ally = &q["nearby"][target];
        let id = key(&ally["id"])?;
        check(
            roll["mode"] == "normal"
                && who != id
                && id != target
                && q["actors"][id].is_object()
                && ally["allied"] == true
                && ally["incapacitated"] == false
                && num(&ally["feet"])? <= num(&extra["feet"])?,
        )?;
    }
    let lvl = num(&a["rider_level"])?.to_string();
    let spec = &extra["levels"][lvl];
    check(a["rider_dice"] == *spec)?;
    let amount = dice(faces, spec, repeat)?;
    ledger["turn_use"][who] = q["turn"].clone();
    Ok(amount)
}

pub(super) fn apply(
    frame: (&Life, &Policy),
    t: &Value,
    q: &Value,
    ledger: &mut Value,
    sources: &Sources,
    probe: bool,
) -> Result<Value> {
    let who = key(&q["recipient"])?;
    let actors = &q["actors"];
    let actor = &actors[who];
    let hit = &q["response"]["strike"];
    let target = key(&hit["target"])?;
    let observed = &q["targets"][target];
    check(
        target != who
            && actors[target]["state"]["target"] == target
            && observed["eligible"] == true,
    )?;
    let kind = key(&hit["kind"])?;
    check(list(&t["attacks"])?.contains(&hit["kind"]))?;
    let feet = num(&observed["feet"])?;
    let unarmed = kind == "unarmed";
    let (spec, profile, long) = if unarmed {
        check(
            hit.get("weapon").is_none()
                && hit["mode"] == "melee"
                && feet <= num(&t["unarmed"]["range"])?,
        )?;
        (&t["unarmed"], &actor["unarmed"], false)
    } else {
        let k = key(&hit["weapon"])?;
        let w = &t["weapons"][k];
        let a = &actor["weapons"][k];
        check(
            w.is_object()
                && a["available"] == true
                && a["dice"] == w["dice"]
                && a["sides"] == w["sides"]
                && a["kind"] == w["kind"],
        )?;
        let far = match key(&hit["mode"])? {
            "melee" => {
                check(feet <= num(&a["reach"])?)?;
                false
            }
            "ranged" if w["ammo"].is_string() => {
                check(feet <= num(&w["long"])?)?;
                feet > num(&w["range"])?
            }
            "thrown" => {
                check(feet <= num(&w["long"])?)?;
                feet > num(&w["range"])?
            }
            _ => return Err(InvalidRequest),
        };
        (w, a, far)
    };
    let mut test = json!({"target":target,"test":"attack","paths":observed["paths"],"roll":{
       "ability":key(&profile["ability"])?,"modifier":profile["bonus"],"faces":hit["faces"],
       "advantage":t["advantage"]==true||flag(&observed["advantage"])?,
       "disadvantage":long||flag(&observed["disadvantage"])?
    }});
    check(hit.get("roll").is_none() && hit.get("critical").is_none() && hit.get("hit").is_none())?;
    if let Some(extra) = t.get("settlement_bonus") {
        let base = profile["bonus"].as_i64().ok_or(InvalidRequest)?;
        test["roll"]["modifier"] = json!(base
            .checked_add(i64::from(num(extra)?))
            .ok_or(InvalidRequest)?);
    }
    test["subject"] = json!(who);
    check(boundary::denied(sources, &test, actors, "reach", None)?.is_empty())?;
    let (roll, landed, crit) = context::strike(sources, actors, who, &test, t)?;
    let mut out =
        json!({"actor":who,"target":target,"event":q["event"],"roll":roll,"critical":crit});
    if probe && landed && who != q["owner"] {
        let factor = if crit { num(&t["multiplier"])? } else { 1 };
        let mut requested = Vec::new();
        let pool = |k: &str, d: &Value| -> Result<Value> {
            let count = num(&d["dice"])?.checked_mul(factor).ok_or(InvalidRequest)?;
            check((1..=256).contains(&count))?;
            Ok(json!({"key":k,"dice":count,"sides":num(&d["sides"])?}))
        };
        if !unarmed && spec.get("fixed").is_none() {
            requested.push(pool("base", spec)?);
        }
        if t["on_hit"].is_object() {
            requested.push(pool("paid", &t["on_hit"])?);
        }
        out["requested"] = json!(requested);
        if actor["rider"] == true {
            let opt = pool("optional", &actor["rider_dice"])?;
            let dummy = json!(vec![1; num(&opt["dice"])? as usize]);
            if precision(
                t,
                q,
                &mut ledger.clone(),
                spec,
                &roll,
                target,
                &dummy,
                factor,
            )
            .is_ok()
            {
                out["optional"] = opt;
            }
        }
    }
    if probe {
        out["landed"] = json!(landed);
        return Ok(out);
    }
    if !landed {
        check(hit.get("damage").is_none())?;
        return Ok(out);
    }
    let repeat = if crit { num(&t["multiplier"])? } else { 1 };
    let damage = &hit["damage"];
    check(damage.as_object().is_some_and(|m| {
        m.keys()
            .all(|k| matches!(k.as_str(), "base" | "paid" | "optional"))
    }))?;
    let base = if unarmed {
        check(damage.get("base").is_none())?;
        num(&spec["base"])?
    } else {
        if let Some(flat) = spec.get("fixed") {
            check(damage.get("base").is_none())?;
            num(flat)?
        } else {
            dice(&damage["base"], spec, repeat)?
        }
    };
    let paid = if t["on_hit"].is_object() {
        dice(&damage["paid"], &t["on_hit"], repeat)?
    } else {
        check(damage.get("paid").is_none())?;
        0
    };
    let optional = if let Some(faces) = damage.get("optional") {
        precision(t, q, ledger, spec, &roll, target, faces, repeat)?
    } else {
        0
    };
    let modifier: i32 = unpack(&profile["modifier"])?;
    settle(
        frame,
        &actors[target],
        spec,
        out,
        (base, modifier, paid, optional),
    )
}

pub(super) fn settle(
    frame: (&Life, &Policy),
    victim: &Value,
    spec: &Value,
    mut out: Value,
    parts: (u32, i32, u32, u32),
) -> Result<Value> {
    let target = key(&out["target"])?;
    let crit = flag(&out["critical"])?;
    let (base, modifier, paid, optional) = parts;
    let total =
        (i64::from(base) + i64::from(modifier) + i64::from(paid) + i64::from(optional)).max(0);
    let mut body = victim.clone();
    let applied = impact(
        frame.0,
        frame.1,
        &mut body,
        target,
        spec,
        total.try_into().map_err(|_| InvalidRequest)?,
        crit,
    )?;
    out["damage"] = json!({"base":base,"modifier":modifier,"contributed":paid,"optional":optional,"kind":spec["kind"]});
    out["impact"] = applied;
    out["after"] = body;
    Ok(out)
}
