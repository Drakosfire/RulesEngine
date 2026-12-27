use super::*;

pub(in super::super) fn speed(sources: &Sources, who: &str, base: u32) -> Result<u32> {
    if exhausted(sources, who) {
        return Ok(0);
    }
    let mods = terms(sources, who);
    let mut speed = base;
    for r in &mods {
        if r["kind"] == "multiply" {
            speed = speed.checked_mul(num(&r["value"])?).ok_or(InvalidRequest)?;
        }
    }
    if !mods.iter().any(|r| r["kind"] == "mobility") {
        for r in mods {
            if r["kind"] == "divide" {
                speed = speed
                    .checked_div(num(&r["value"])?)
                    .ok_or(InvalidArtifact)?;
            }
        }
    }
    Ok(speed)
}

pub(super) fn derive(sources: &Sources, e: &Value, who: &str) -> Result<Value> {
    let mut base = i64::from(num(&e["base_ac"])?);
    let mut adjustment = 0;
    let mut passive = i64::from(num(&e["passive"])?);
    let mut swim = false;
    for r in terms(sources, who) {
        match key(&r["kind"])? {
            "adjust" if r["field"] == "ac" => {
                adjustment += r["amount"].as_i64().ok_or(InvalidArtifact)?
            }
            "adjust" if r["field"] == "perception" => {
                passive += r["amount"].as_i64().ok_or(InvalidArtifact)?
            }
            "base_ac" => {
                base =
                    i64::from(num(&r["constant"])?) + i64::from(unpack::<i32>(&e["dex_modifier"])?)
            }
            "mobility" => swim = true,
            _ => (),
        }
    }
    let rate = speed(sources, who, num(&e["speed"])?)?;
    Ok(
        json!({"ac":base+adjustment,"passive":passive,"speed":rate,"swim":swim.then_some(rate),"ignore_terrain":swim,"incapacitated":exhausted(sources,who)}),
    )
}

fn cost(e: &Value) -> Result<Option<&str>> {
    Ok(match key(&e["kind"])? {
        "command" | "task" => e.get("action").map(key).transpose()?,
        "perform" => Some(key(&e["action"])?),
        "dash" | "direct" => Some("Bonus Action"),
        "submerge" if e["fall"] == false => Some("Bonus Action"),
        "escape" | "study" | "inspect" | "move_sensor" | "move_image" => Some("Action"),
        "delegate" => Some("Reaction"),
        _ => None,
    })
}
pub(in super::super) fn allow(sources: &Sources, e: &Value, spent: &query::Spent) -> Result<bool> {
    if !sources.values().any(|s| s.terms["context"].is_object()) {
        return Ok(true);
    }
    let Some(c) = cost(e)? else { return Ok(true) };
    let who = key(&e["actor"])?;
    let turn = num(&e["turn"])?;
    if exhausted(sources, who) {
        return Ok(false);
    }
    for r in terms(sources, who) {
        if r["kind"] == "deny" && r["cost"] == c {
            return Ok(false);
        }
        if r["kind"] == "exclusive"
            && list(&r["costs"])?.contains(&json!(c))
            && spent.iter().any(|(a, t, k)| {
                a == who
                    && *t == turn
                    && k != c
                    && matches!(&**k, "Action" | "Bonus Action" | "Extra")
            })
        {
            if c == "Bonus Action" || spent.contains(&(who.into(), turn, "Bonus Action".into())) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
pub(in super::super) fn perform(
    sources: &Sources,
    e: &Value,
    spent: &mut query::Spent,
) -> Result<Value> {
    let who = key(&e["actor"])?;
    let turn = num(&e["turn"])?;
    let c = key(&e["action"])?;
    let op = key(&e["method"])?;
    let extra = matches!(e.get("extra"), Some(Value::Bool(true)));
    check(
        matches!(c, "Action" | "Bonus Action" | "Reaction")
            && (c == "Reaction" || e["owner"] == who)
            && e["available"] == true
            && e["can_act"] == true,
    )?;
    let mods = terms(sources, who);
    let attacks = if op == "Attack" {
        let n = num(&e["attacks"])?;
        check(n > 0)?;
        n
    } else {
        check(e.get("attacks").is_none())?;
        0
    };
    if extra {
        check(c == "Action")?;
        if !mods.iter().any(|r| {
            r["kind"] == "opportunity"
                && r["actions"]
                    .as_array()
                    .is_some_and(|a| a.contains(&e["method"]))
                && r["attacks"]
                    .as_u64()
                    .is_some_and(|n| u64::from(attacks) <= n)
        }) {
            return Ok(json!({"allowed":false}));
        }
    }
    let mut chance = None;
    for r in mods {
        if r["kind"] == "limit_attacks" && attacks > num(&r["value"])? {
            return Ok(json!({"allowed":false}));
        }
        if r["kind"] == "failure"
            && op == "cast"
            && list(&e["components"])?.contains(&r["component"])
        {
            chance = Some(num(&r["percent"])?);
        }
    }
    let failed = if let Some(p) = chance {
        let n = num(&e["percentile"])?;
        check((1..=100).contains(&n))?;
        n <= p
    } else {
        check(e.get("percentile").is_none())?;
        false
    };
    let charge = if extra { "Extra" } else { c };
    check(spent.insert((who.into(), turn, charge.into())))?;
    Ok(json!({"allowed":true,"spent":charge,"failed":failed}))
}
