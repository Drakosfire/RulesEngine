//! A complete intrinsic profile supplies the numbers. The host observes the target and rolls.
mod components;
mod consequence;
use super::*;
use crate::action_factory::Session;
pub(in crate::lifecycle::subscriptions::life::composition) use consequence::posture;

pub(super) fn exact(v: &Value, names: &[&str]) -> Result<()> {
    let obj = v.as_object().ok_or(InvalidRequest)?;
    check(obj.len() == names.len() && names.iter().all(|name| obj.contains_key(*name)))
}

fn outside_normal(limits: &Value, mode: &str, feet: u32) -> Result<bool> {
    let bounds = list(&limits[mode])?;
    let normal = num(bounds.first().ok_or(InvalidArtifact)?)?;
    check(normal > 0)?;
    let far = match bounds {
        [_] => normal,
        [_, long] if mode == "ranged" => {
            let n = num(long)?;
            check(n > normal)?;
            n
        }
        _ => return Err(InvalidArtifact),
    };
    check(feet <= far)?;
    Ok(feet > normal)
}

fn basis(
    spec: &Value,
    critical: bool,
    factor: u32,
    session: &mut Session,
    component: Option<usize>,
) -> Result<Option<(u32, i32)>> {
    if let Some(fixed) = spec.get("fixed") {
        exact(spec, &["fixed", "kind"])?;
        return Ok(Some((num(fixed)?, 0)));
    }
    exact(spec, &["average", "dice", "sides", "modifier", "kind"])?;
    let count = num(&spec["dice"])?
        .checked_mul(if critical { factor } else { 1 })
        .ok_or(InvalidArtifact)?;
    let sides = num(&spec["sides"])?;
    let average = num(&spec["average"])?;
    let offset: i32 = unpack(&spec["modifier"])?;
    check((1..=256).contains(&count) && (2..=100).contains(&sides))?;
    let mut prompt = json!({"kind":"damage","critical":critical,"pools":[{"dice":count,"sides":sides}],"modifier":offset});
    if let Some(index) = component {
        prompt["component"] = json!(index);
        prompt["damage_type"] = spec["kind"].clone();
    }
    if !critical {
        prompt["average"] = json!(average);
    }
    let Some(answer) = session.ask(prompt)? else {
        return Ok(None);
    };
    if !critical && answer == "average" {
        return Ok(Some((average, 0)));
    }
    Ok(Some((pool(&answer, count, sides)?, offset)))
}

pub(super) fn execute(
    frame: (&Life, &Policy),
    pin: &str,
    t: &Value,
    q: &Value,
    id: &str,
    programs: &Value,
) -> Result<Value> {
    let outcome = roll(frame, pin, t, q, id, programs)?;
    if outcome["status"] == "ask" {
        return Ok(outcome);
    }
    let cost = &t["cost"];
    let after = pay(q, cost)?;
    Ok(json!({"status":"settled","strike":outcome["strike"],"ledger":after,"debit":cost}))
}

pub(super) fn pay(q: &Value, cost: &Value) -> Result<Value> {
    let who = key(&q["owner"])?;
    let account = key(&cost["pool"])?;
    let amount = num(&cost["amount"])?;
    let ledger = &q["ledger"];
    let left = num(&ledger["pools"][who][account])?;
    check(amount > 0 && left >= amount)?;
    let mut after = window::close(q, ledger.clone(), false)?;
    after["pools"][who][account] = json!(left - amount);
    Ok(after)
}

pub(super) fn roll(
    frame: (&Life, &Policy),
    pin: &str,
    t: &Value,
    q: &Value,
    id: &str,
    programs: &Value,
) -> Result<Value> {
    exact(t, &["profile", "natural", "cost", "multiplier"])?;
    let p = &t["profile"];
    let mut fields = vec![
        "owner",
        "bonus",
        "distances",
        "damage",
        "comparison",
        "target",
    ];
    if p.get("on_hit").is_some() {
        fields.push("on_hit");
    }
    exact(p, &fields)?;
    check(p["comparison"] == "gte" && p["target"] == json!({"selection":"observed","count":1}))?;
    exact(
        q,
        &[
            "action", "actors", "owner", "grant", "event", "revision", "expected", "ledger",
            "turn", "cursor", "sources", "target", "observed", "answers",
        ],
    )?;
    // Profile bonuses have no assumed ability. Do not silently drop other contributors.
    check(list(&q["sources"])?.is_empty())?;
    let who = key(&q["owner"])?;
    let actor = &q["actors"][who];
    let owner = key(&p["owner"])?;
    let ledger = &q["ledger"];
    let grant = &q["grant"];
    check(
        actor["definition"] == owner
            && actor["can_act"] == true
            && grant["definition"] == owner
            && num(&actor["version"])? > 0
            && grant["version"] == actor["version"]
            && ledger["owner"] == who
            && ledger["turn"] == q["turn"],
    )?;
    let cost = &t["cost"];
    exact(cost, &["pool", "amount"])?;
    let account = key(&cost["pool"])?;
    let amount = num(&cost["amount"])?;
    let left = num(&ledger["pools"][who][account])?;
    check(amount > 0 && left >= amount)?;

    let target = key(&q["target"])?;
    let victim = &q["actors"][target];
    let observed = &q["observed"];
    exact(
        observed,
        &["mode", "feet", "eligible", "advantage", "disadvantage"],
    )?;
    check(target != who && observed["eligible"] == true && victim["state"]["target"] == target)?;
    for data in [actor, victim] {
        let state: State = unpack(&data["state"])?;
        let mut body: Actor = unpack(&data["actor"])?;
        body.check(state.hp, state.maximum, &frame.0.rules)?;
        check(!body.dead)?;
    }
    let grant = p
        .get("on_hit")
        .map(|r| consequence::applies(r, victim))
        .transpose()?
        .flatten();
    let source_posture = consequence::posture(actor, programs)?;
    let active = consequence::posture(victim, programs)?;
    let ac = num(&victim["ac"])?;
    let mode = key(&observed["mode"])?;
    let long = outside_normal(&p["distances"], mode, num(&observed["feet"])?)?;
    let (better, worse) = area::posture_modes(source_posture.is_some(), active, &observed["feet"])?;
    let adv = flag(&observed["advantage"])? || better;
    let dis = flag(&observed["disadvantage"])? || long || worse;
    let mut query = q.clone();
    let answers = query
        .as_object_mut()
        .ok_or(InvalidRequest)?
        .remove("answers")
        .ok_or(InvalidRequest)?;
    let mut session = Session {
        context: hash(&json!([pin, query])),
        answers: list(&answers)?.to_vec().into_iter(),
        pending: None,
    };
    let n = if adv == dis { 1 } else { 2 };
    let Some(faces) = session
        .ask(json!({"kind":"attack","modifier":p["bonus"],"pools":[{"dice":n,"sides":20}]}))?
    else {
        return session.pending();
    };
    let test = json!({"faces":faces,"modifier":p["bonus"],"advantage":adv,"disadvantage":dis});
    let mut roll = contributions::contest(&test, false, false, 0)?;
    roll["success"] = json!(roll["total"].as_i64().ok_or(InvalidRequest)? >= i64::from(ac));
    let (landed, critical) = resolve_face(t, &mut roll)?;
    let mut out =
        json!({"actor":who,"target":target,"event":q["event"],"roll":roll,"critical":critical});
    if landed {
        let spec = &p["damage"];
        let factor = num(&t["multiplier"])?;
        if let Some(parts) = spec.get("components") {
            exact(spec, &["components"])?;
            let Some(hit) = components::Hit::collect(list(parts)?, critical, factor, &mut session)?
            else {
                return session.pending();
            };
            out = hit.settle(frame, victim, out)?;
        } else {
            let Some((base, modifier)) = basis(spec, critical, factor, &mut session, None)? else {
                return session.pending();
            };
            out = strike::settle(frame, victim, spec, out, (base, modifier, 0, 0))?;
        }
        // Life tracks independent causes of unconsciousness. This ongoing
        // contribution must survive zero damage without adding a second cause.
        if let Some(g) = grant {
            if active.is_none() && out["after"]["actor"]["dead"] != true {
                out["after"]["posture"] = json!(id);
                out["grant"] = g.clone();
            }
        }
    }
    check(session.answers.next().is_none())?;
    Ok(json!({"status":"rolled","strike":out}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delivery_and_boundaries() {
        let ranges = json!({"melee":[10],"ranged":[30,90]});
        assert!(!outside_normal(&ranges, "melee", 10).unwrap());
        assert!(outside_normal(&ranges, "melee", 11).is_err());
        assert!(!outside_normal(&ranges, "ranged", 30).unwrap());
        assert!(outside_normal(&ranges, "ranged", 90).unwrap());
        assert!(outside_normal(&ranges, "ranged", 91).is_err());
        assert!(outside_normal(&ranges, "other", 1).is_err());
    }
    #[test]
    fn fixed_does_not_roll_and_critical_excludes_average() {
        let mut s = Session {
            context: String::new(),
            answers: vec![].into_iter(),
            pending: None,
        };
        let fixed = json!({"fixed":2,"kind":"a"});
        assert_eq!(basis(&fixed, true, 2, &mut s, None).unwrap(), Some((2, 0)));
        let d = json!({"dice":2,"sides":8,"modifier":-1,"average":8,"kind":"a"});
        assert!(basis(&d, true, 2, &mut s, None).unwrap().is_none());
        let ask = s.pending().unwrap();
        assert_eq!(ask["decision"]["pools"][0]["dice"], 4);
        assert!(ask["decision"].get("average").is_none());
        s.answers = vec![json!({"request":ask["request"],"value":"average"})].into_iter();
        assert!(basis(&d, true, 2, &mut s, None).is_err());
    }
}
