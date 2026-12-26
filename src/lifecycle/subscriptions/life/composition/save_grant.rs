//! Controls-only replay. The host supplies positions, immunity, rolls and the ordered
//! turn stream. A choice belongs to a cast recipient, never to the spell program.
use super::*;
use std::collections::BTreeMap;

fn flag(v: &Value) -> Result<bool> {
    v.as_bool().ok_or(InvalidRequest)
}

fn save(step: &Value, dc: u32, roll: &Value) -> Result<bool> {
    check(roll.as_object().is_some_and(|r| r.len() == 3))?;
    let face = num(&roll["face"])?;
    let bonus: i32 = unpack(&roll["modifier"])?;
    check((1..=20).contains(&face))?;
    saved(
        &roll["ability"],
        &step["ability"],
        i64::from(face) + i64::from(bonus),
        dc,
    )
}

fn consequence(active: &BTreeMap<&str, &str>, step: &Value, e: &Value) -> Result<Value> {
    let definition = |id: &str| active.get(id).map(|choice| &step["conditions"][*choice]);
    let who = key(&e["actor"])?;
    if e["kind"] == "check" {
        let sense = key(&e["requires"])?;
        let fails = definition(who).is_some_and(|term| term["fails_checks_requiring"] == sense);
        return Ok(json!({"automatic_failure":fails}));
    }
    let affected = |id: &str, mode: &str| -> Result<bool> {
        match definition(id) {
            None => Ok(false),
            Some(term) => Ok(list(&term["attack_roll_modifiers"])?
                .iter()
                .any(|m| m == mode)),
        }
    };
    let advantage = flag(&e["advantage"])? || affected(key(&e["against"])?, "incoming_advantage")?;
    let disadvantage = flag(&e["disadvantage"])? || affected(who, "outgoing_disadvantage")?;
    let mode = match (advantage, disadvantage) {
        (true, false) => "advantage",
        (false, true) => "disadvantage",
        _ => "normal",
    };
    Ok(json!({"mode":mode}))
}

pub(super) fn resolve(p: &Value, q: &Value) -> Result<Value> {
    let step = &p["steps"][0];
    let source = key(&q["cast"])?;
    let caster = key(&q["caster"])?;
    let dc = num(&q["grant"]["dc"])?;
    let mut at = num(&q["start"])?;
    let expires = at
        .checked_add(num(&p["duration"]["rounds"])?)
        .ok_or(InvalidRequest)?;
    let maintained = flag(&p["concentration"])?;
    let mut focus = q["concentration"].clone();
    check(focus.is_null() || key(&focus)? != source)?;
    if maintained {
        focus = json!(source);
    }
    let mut active = BTreeMap::new();
    let mut applied = BTreeMap::new();
    let mut independent = BTreeMap::new();
    let rows = list(&q["selected"])?;
    check(dc > 0 && !rows.is_empty() && rows.len() <= capacity(p, q)? as usize)?;
    for row in rows {
        let who = key(&row["actor"])?;
        let choice = key(&row["choice"])?;
        let term = step["conditions"].get(choice).ok_or(InvalidRequest)?;
        check(
            q["actors"][who]["state"]["target"] == who
                && num(&row["distance"])? <= num(&p["feet"])?
                && (!flag(&step["visible_required"])? || flag(&row["visible"])?)
                && !applied.contains_key(who),
        )?;
        let other: Set<String> = unpack(&row["independent"])?;
        check(!other.contains(source) && other.iter().all(|id| !id.trim().is_empty()))?;
        independent.insert(who, other);
        let immune: Set<String> = unpack(&row["immunities"])?;
        let passed = save(step, dc, &row["roll"])?;
        let blocked = immune.contains(choice);
        if !blocked && !passed {
            active.insert(who, choice);
        }
        applied.insert(
            who,
            json!({"choice":choice,"success":passed,"immune":blocked,
            "lost":if !blocked && !passed { &term["lost"] } else {&Value::Null}}),
        );
    }
    check(applied.contains_key(key(&q["target"])?))?;
    let mut seen = Set::new();
    let mut retries = Set::new();
    let mut trace = vec![];
    for e in list(&q["events"])? {
        let tick = num(&e["tick"])?;
        let who = key(&e["actor"])?;
        check(tick >= at && seen.insert(key(&e["id"])?))?;
        at = tick;
        if at >= expires {
            active.clear();
        }
        let kind = key(&e["kind"])?;
        if kind == "turn_end" {
            check(
                retries.insert((who, tick))
                    && e.get("choice").is_none()
                    && (who == caster || q["actors"][who]["state"]["target"] == who),
            )?;
        }
        let due = kind == "turn_end" && active.contains_key(who) && !step["retry"].is_null();
        check(due == e.get("roll").is_some())?;
        let result = match kind {
            "turn_end" if due => {
                check(e["cast"] == source)?;
                let success = save(step, dc, &e["roll"])?;
                if success {
                    active.remove(who);
                }
                json!({"success":success})
            }
            "turn_end" | "elapsed" => Value::Null,
            "concentration_end" => {
                check(who == caster && e["cast"] == focus && focus.is_string())?;
                if maintained {
                    active.clear();
                }
                focus = Value::Null;
                Value::Null
            }
            "attack" | "check" => {
                check(who == caster || q["actors"][who]["state"]["target"] == who)?;
                if kind == "attack" {
                    let defender = key(&e["against"])?;
                    check(
                        defender == caster || q["actors"][defender]["state"]["target"] == defender,
                    )?;
                }
                consequence(&active, step, e)?
            }
            _ => return Err(InvalidRequest),
        };
        trace.push(json!({"id":e["id"],"result":result,"active":active}));
    }
    if maintained && active.is_empty() {
        focus = Value::Null;
    }
    Ok(
        json!({"cast":source,"program":hash(p),"expires":expires,"dc":dc,"applied":applied,
              "active":active,"independent":independent,"concentration":focus,"trace":trace}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_and_maintained_use_the_same_grant() {
        let mut p = json!({"feet":60,"duration":{"rounds":2},"concentration":false,
            "steps":[{"ability":"Wisdom","visible_required":false,
            "conditions":{"x":{"lost":"hearing","attack_roll_modifiers":[]}}}]});
        let mut q = json!({"cast":"g","caster":"a","target":"b","concentration":"old","start":0,
            "grant":{"dc":14},"actors":{"b":{"state":{"target":"b"}}},
            "selected":[{"actor":"b","choice":"x","distance":50,"immunities":[],"independent":[],
            "roll":{"ability":"Wisdom","face":12,"modifier":1}}],
            "events":[{"id":"1","tick":1,"actor":"b","kind":"turn_end"}]});
        let r = resolve(&p, &q).unwrap();
        assert_eq!(r["active"]["b"], "x");
        assert_eq!(r["concentration"], "old");
        p["concentration"] = json!(true);
        assert_eq!(resolve(&p, &q).unwrap()["concentration"], "g");
        q["events"][0] =
            json!({"id":"1","tick":1,"actor":"a","kind":"concentration_end","cast":"g"});
        assert_eq!(resolve(&p, &q).unwrap()["active"], json!({}));
        q["events"][0]["tick"] = json!(2);
        q["events"][0]["kind"] = json!("elapsed");
        assert_eq!(resolve(&p, &q).unwrap()["concentration"], Value::Null);
    }
}
