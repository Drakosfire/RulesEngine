//! Replay one immutable, runner-pinned program over a supplied snapshot.
//! Only compiled consequences run. No world access or submitted executable events.
mod actions;
mod bindings;
mod grant;
mod outcomes;
mod save_grant;
use super::*;
use crate::action_factory::{funded_slots, reaction::evaluate_window};
use applicability::interactions::attacks::resolve_face;

fn check(ok: bool) -> Result<()> {
    if ok {
        Ok(())
    } else {
        Err(InvalidRequest)
    }
}
fn num(x: &Value) -> Result<u32> {
    x.as_u64()
        .and_then(|v| v.try_into().ok())
        .ok_or(InvalidRequest)
}
fn key(x: &Value) -> Result<&str> {
    x.as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or(InvalidRequest)
}
fn list(x: &Value) -> Result<&[Value]> {
    x.as_array().map(|a| a.as_slice()).ok_or(InvalidRequest)
}
fn unpack<T: serde::de::DeserializeOwned>(x: &Value) -> Result<T> {
    serde_json::from_value(x.clone()).map_err(|_| InvalidRequest)
}
fn hash(x: &Value) -> String {
    hex_sha256(x.to_string().as_bytes())
}
fn pool(faces: &Value, n: u32, sides: u32) -> Result<u32> {
    let rolls = list(faces)?;
    check(n > 0 && n <= 256 && rolls.len() == n as usize && (2..=100).contains(&sides))?;
    rolls.iter().try_fold(0, |sum, x| {
        let f = num(x)?;
        check((1..=sides).contains(&f))?;
        Ok(sum + f)
    })
}

pub fn batch(life: &Life, policy: &Policy, pin: &str, b: &Value) -> Result<Value> {
    check(life.allocation == policy.digest && hash(&b["programs"]) == pin)?;
    if b["bind"] == true {
        return bindings::project(&b["programs"]);
    }
    let cases = list(&b["cases"])?;
    check(cases.len() <= 4096)?;
    let mut results = vec![];
    for q in cases {
        let id = key(&q["action"])?;
        let spec = b["programs"].get(id).ok_or(InvalidArtifact)?;
        results.push(match execute(life, policy, pin, id, spec, q) {
            Ok(v) => v,
            Err(InvalidRequest) => json!({"status":"hold"}),
            Err(e) => return Err(e),
        });
    }
    Ok(Value::Array(results))
}

fn payment(pin: &str, id: &str, p: &Value, q: &Value) -> Result<Value> {
    let grant = &q["grant"];
    let ledger = &q["ledger"];
    let slot = num(&q["slot"])?;
    let revision = num(&q["revision"])?;
    check(
        revision > 0
            && q["revision"] == q["expected"]
            && grant["actor"] == q["caster"]
            && grant["action"] == id
            && grant["level"] == p["level"]
            && slot <= 9
            && q["eligible"] == true,
    )?;
    if p["price"] == 0 {
        check(slot == 0 && grant["usage"] == "cantrip")?;
        return Ok(json!({"spent":0}));
    }
    check(grant["usage"] == "spell_slots" && p["price"] == 1)?;
    let mut price = json!({"spent":1,"slot":slot});
    if !p["window"].is_null() {
        let mut window = q["window"].clone();
        check(window.is_object())?;
        check(
            window["event"]["revision"] == revision && window["snapshot"]["revision"] == revision,
        )?;
        window["grant"] = grant.clone();
        let routes = json!([{"id":id,"steps":[{"op":"reaction_eligibility","event":p["window"],
            "timing":p["timing"],"refresh":p["refresh"],"level":p["level"],"turn_limit":p["turn_limit"],"price":p["price"]}]}]);
        let response = evaluate_window(&routes, pin, window.clone())?;
        check(
            response["status"] == "eligible"
                && response["participant"] == q["target"]
                && p["recipient"] == "event_source"
                && list(&response["levels"])?.contains(&q["slot"]),
        )?;
        let before = num(&window["snapshot"]["remaining"][slot.to_string()])?;
        price["remaining"] = json!(before.checked_sub(1).ok_or(InvalidRequest)?);
        price["event"] = response["event"].clone();
        price["reaction_at"] = window["snapshot"]["cursor"].clone();
        price["context"] = response["context"].clone();
    } else {
        let options = funded_slots(grant, ledger, p)?;
        let ch = options
            .iter()
            .find(|v| v["level"] == slot)
            .ok_or(InvalidRequest)?;
        price["remaining"] = json!(num(&ch["remaining"])? - 1);
    }
    Ok(price)
}

fn capacity(p: &Value, q: &Value) -> Result<u32> {
    let mut limit = 1;
    if let Some(scale) = p.get("capacity") {
        let extra = num(&q["slot"])?
            .checked_sub(num(&scale["base_slot"])?)
            .ok_or(InvalidRequest)?;
        let base = num(&scale["base_targets"])?;
        limit = extra
            .checked_mul(num(&scale["extra_targets_per_slot"])?)
            .and_then(|x| x.checked_add(base))
            .ok_or(InvalidArtifact)?;
    }

    Ok(limit)
}

fn saved(ability: &Value, expected: &Value, total: i64, dc: u32) -> Result<bool> {
    check(ability == expected)?;
    Ok(total >= i64::from(dc))
}

fn range(p: &Value, q: &Value) -> Result<()> {
    if p["window"].is_object() {
        return Ok(());
    }
    check(p["recipient"] == "selected")?;
    if p["feet"].is_null() {
        return check(q["touch"] == true);
    }
    let mut max = num(&p["feet"])?;
    if let Some(tiers) = p["steps"][0]["range_by_level"].as_object() {
        let level = num(&q["level"])?;
        check((1..=20).contains(&level))?;
        max = (1..=level)
            .rev()
            .find_map(|l| tiers.get(&l.to_string()))
            .map(num)
            .ok_or(InvalidRequest)??;
    }
    check(num(&q["distance"])? <= max)
}

fn stabilize(life: &Life, policy: &Policy, step: &Value, q: &Value) -> Result<Value> {
    let name = key(&q["target"])?;
    let data = &q["actors"][name];
    let state: State = unpack(&data["state"])?;
    let mut actor: Actor = unpack(&data["actor"])?;
    actor.check(state.hp, state.maximum, &life.rules)?;
    check(
        state.target == name
            && state.hp == num(&step["at_hp"])?
            && !actor.dead
            && step["alive"] == true
            && step["regain"] == life.rules.recovery_hp
            && step["recovery"] == format!("1d{}_hours", life.rules.hours_die),
    )?;
    actor.reset(true);
    life.replay(
        policy,
        unpack(&json!({"actor":actor,"state":state,"events":q["events"]}))?,
    )
}
// Proposed consequences are resolved before any downstream drop is committed.
fn maintained(p: &Value, q: &Value) -> Result<Value> {
    let source = key(&q["cast"])?;
    let target = key(&q["target"])?;
    let caster = key(&q["caster"])?;
    let mut active = true;
    let mut trace = vec![];
    let start = num(&q["start"])?;
    let expiry = start
        .checked_add(num(&p["duration"]["rounds"])?)
        .ok_or(InvalidRequest)?;
    let mut at = start;
    let mut seen = Set::new();
    check(list(&q["events"])?.len() <= 4096)?;
    let independent: Set<String> = unpack(&q["independent"])?;
    check(!independent.contains(source))?;
    for e in list(&q["events"])? {
        let t = num(&e["tick"])?;
        check(t >= at && seen.insert(key(&e["id"])?))?;
        at = t;
        active &= t < expiry;
        let kind = key(&e["kind"])?;
        let who = key(&e["actor"])?;
        match kind {
            "concentration_end" | "end_grant" => {
                key(&e["cast"])?;
            }
            "attack" | "check" | "drop_to_zero" | "instant_death" => {}
            _ => return Err(InvalidRequest),
        }
        let mut change = Value::Null;
        if kind == "concentration_end"
            && who == caster
            && e["cast"] == source
            && p["concentration"] == true
        {
            active = false;
        }
        if kind == "end_grant" && who == target && e["cast"] == source {
            active = false;
        }
        if active && who == target {
            for step in list(&p["steps"])? {
                if step["before"] != kind {
                    continue;
                }
                let applies = match key(&step["op"])? {
                    "replace_hp" => num(&e["from"])? > 0 && num(&e["proposed"])? == 0,
                    "negate" => !e["damage"].as_bool().ok_or(InvalidRequest)?,
                    _ => return Err(InvalidArtifact),
                };
                if applies {
                    check(e["priority_clear"] == true)?;
                    change = if step["op"] == "replace_hp" {
                        json!({"hp":step["hp"]})
                    } else {
                        json!({"negated":true})
                    };
                    active = false;
                    break;
                }
            }
        }
        let mut sources = independent.clone();
        if active {
            sources.insert(source.into());
        }
        trace.push(json!({"active":active,"id":e["id"],"sources":sources,"replacement":change,"benefits":Value::Null}));
    }
    Ok(
        json!({"source":source,"recipient":target,"until":expiry,"active":active,"trace":trace,"concentration":p["concentration"]}),
    )
}

fn impact(
    life: &Life,
    policy: &Policy,
    data: &mut Value,
    who: &str,
    step: &Value,
    amount: u32,
    critical: bool,
) -> Result<Value> {
    let state: State = unpack(&data["state"])?;
    let mut a: Actor = unpack(&data["actor"])?;
    check(state.target == who)?;
    a.check(state.hp, state.maximum, &life.rules)?;
    check(!a.dead)?;
    if amount == 0 {
        return Ok(json!({"who":who,"amount":0}));
    }
    let h = policy.allocate(state, key(&step["kind"])?, amount)?;
    check(
        life.rules
            .apply(
                &mut a,
                &h,
                Choices {
                    critical,
                    ..Default::default()
                },
            )?
            .is_none(),
    )?;
    let v = a.view(
        h.hp as u32,
        h.before.maximum,
        h.temporary as u32,
        &life.rules,
    );
    data["actor"] = json!(a);
    data["state"]["hp"] = json!(h.hp);
    data["state"]["temporary"] = json!(h.temporary);
    Ok(json!({"who":who,"amount":amount,"allocation":h,"life":v}))
}

fn instantaneous(life: &Life, policy: &Policy, p: &Value, q: &Value) -> Result<Value> {
    let target = key(&q["target"])?;
    let mut actors = q["actors"].clone();
    check(actors.is_object() && actors.get(target).is_some())?;
    let mut trace = vec![];
    let mut attack = None;
    let mut saves = Map::new();
    for s in list(&p["steps"])? {
        match key(&s["op"])? {
            "stabilize" => trace.push(stabilize(life, policy, s, q)?),
            "attack" => {
                let face = num(&q["face"])?;
                check((1..=20).contains(&face))?;
                let bonus: i32 = unpack(&q["grant"]["attack"])?;
                let ac: i32 = unpack(&actors[target]["ac"])?;
                let total = bonus.checked_add(face as i32).ok_or(InvalidRequest)?;
                let mut roll = json!({"face":face,"success":total>=ac});
                let (hit, crit) = resolve_face(s, &mut roll)?;
                attack = Some((hit, crit));
                trace.push(json!({"hit":hit,"critical":crit,"total":total}));
            }
            "save" => {
                let dc = num(&q["grant"]["dc"])?;
                let mut targets = Set::from([target]);
                if s["recipients"] == "target_and_neighbors" {
                    let radius = num(&s["radius"])?;
                    for entry in list(&q["neighbors"])? {
                        check(
                            num(&entry["distance"])? <= radius
                                && targets.insert(key(&entry["id"])?),
                        )?;
                    }
                }
                check(q["saves"].as_object().ok_or(InvalidRequest)?.len() == targets.len())?;
                for who in targets {
                    let result = &q["saves"][who];
                    let total: i32 = unpack(&result["total"])?;
                    saves.insert(
                        who,
                        saved(&result["ability"], &s["ability"], total.into(), dc)?,
                    );
                }
                trace.push(json!({"success":saves}));
            }
            "damage" => {
                let count = num(&s["count"])?;
                let sides = num(&s["sides"])?;
                if s["when"] == "hit" {
                    let (hit, critical) = attack.ok_or(InvalidArtifact)?;
                    if hit {
                        let amount = pool(&q["hit"], count * if critical { 2 } else { 1 }, sides)?;
                        trace.push(impact(
                            life,
                            policy,
                            &mut actors[target],
                            target,
                            s,
                            amount,
                            critical,
                        )?);
                    } else {
                        check(q["hit"].is_null())?
                    }
                } else {
                    check(!saves.is_empty())?;
                    let up = num(&q["slot"])?
                        .checked_sub(num(&p["level"])?)
                        .ok_or(InvalidRequest)?;
                    let amount = pool(&q["damage"], count + up * num(&s["growth"])?, sides)?;
                    for (who, success) in &saves {
                        let n = if !success {
                            amount
                        } else if s["divisor"].is_null() {
                            0
                        } else {
                            amount
                                .checked_div(num(&s["divisor"])?)
                                .ok_or(InvalidArtifact)?
                        };
                        trace.push(impact(life, policy, &mut actors[*who], who, s, n, false)?);
                    }
                }
            }
            _ => return Err(InvalidArtifact),
        }
    }
    Ok(json!({"trace":trace}))
}

fn execute(
    life: &Life,
    policy: &Policy,
    pin: &str,
    id: &str,
    p: &Value,
    q: &Value,
) -> Result<Value> {
    key(&q["caster"])?;
    key(&q["target"])?;
    let save_grant = matches!(
        p["steps"][0]["op"].as_str(),
        Some("save_grant" | "linked_save")
    );
    let partial = p["held"].as_array().is_some_and(|holds| !holds.is_empty());
    check(!partial || q["components_only"] == true)?;
    let action = p["steps"][0]["op"] == "linked_action";
    if !save_grant && !action {
        range(p, q)?;
    }
    let price = payment(pin, id, p, q)?;
    if price.get("event").is_some() {
        match q["accept"].as_bool() {
            None => return Ok(json!({"status":"ask","context":price["context"]})),
            Some(false) => return Ok(json!({"status":"declined"})),
            Some(true) => check(q["context"] == price["context"])?,
        }
    }
    let result = if action {
        actions::resolve(life, policy, p, q)?
    } else if save_grant {
        let mut actors = q["actors"].clone();
        save_grant::evaluate(p, q, |id, term, amount| {
            impact(life, policy, &mut actors[id], id, term, amount, false)
        })?
    } else if p["steps"][0]["op"] == "grant" {
        grant::resolve(p, q)?
    } else if p["duration"].is_object() {
        maintained(p, q)?
    } else {
        instantaneous(life, policy, p, q)?
    };
    if partial {
        return Ok(json!({"status":"component","held":p["held"],"quote":price,"result":result}));
    }
    Ok(json!({"status":"settled","payment":price,"result":result}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_is_bound_to_authorized_funding() {
        let spec = json!({"level":1,"turn_limit":1,"price":1});
        let mut q = json!({"caster":"a","eligible":true,"expected":3,"revision":3,"slot":2,
            "grant":{"usage":"spell_slots","actor":"a","action":"x","level":1,"pools":{"2":3}},
            "ledger":{"turn_spends":0,"authorized_pools":["2"],"remaining":{"2":1}}});
        assert_eq!(payment("p", "x", &spec, &q).unwrap()["remaining"], 0);
        q["expected"] = json!(2);
        assert!(payment("p", "x", &spec, &q).is_err());
        q["expected"] = json!(3);
        q["ledger"]["authorized_pools"] = json!([]);
        assert!(payment("p", "x", &spec, &q).is_err());
    }
    #[test]
    fn replacement_is_single_use_and_requires_priority() {
        let p = json!({"steps":[{"op":"replace_hp","before":"drop_to_zero","hp":3}],"duration":{"rounds":2}});
        let hit = json!({"actor":"b","id":"one","tick":1,"kind":"drop_to_zero","from":8,"proposed":0,"priority_clear":true});
        let mut q = json!({"cast":"cast","target":"b","caster":"c","start":0,"independent":[],"events":[hit,hit]});
        assert!(maintained(&p, &q).is_err());
        q["events"][1]["id"] = json!("two");
        let value = maintained(&p, &q).unwrap();
        assert_eq!(value["trace"][0]["replacement"]["hp"], 3);
        assert!(value["trace"][1]["replacement"].is_null());
        q["events"][0]["priority_clear"] = json!(false);
        assert!(maintained(&p, &q).is_err());
    }
    #[test]
    fn invalid_dice_never_default() {
        assert!(pool(&json!([0, 5]), 2, 6).is_err());
        assert!(pool(&json!([1, 7]), 2, 6).is_err());
        assert!(pool(&json!([1, 5]), 3, 6).is_err());
        assert_eq!(pool(&json!([1, 5]), 2, 6).unwrap(), 6);
    }
}
