//! Shared settlement for linked actions in the offline probe. A single private
//! snapshot spans every roll. Only the outer dispatcher quotes or pays.
use super::*;
use crate::damage::{Growth, Level};
use applicability::interactions::attacks::next_roll;

struct Cast<'a> {
    life: &'a Life,
    policy: &'a Policy,
    q: &'a Value,
    actors: Value,
    modifiers: Vec<next_roll::Modifier>,
}

pub(super) fn quantity(term: &Value, p: &Value, q: &Value) -> Result<u32> {
    let n = num(&term["count"])?;
    let Some(raw) = term.get("growth") else {
        return Ok(n);
    };
    let growth: Growth = unpack(raw)?;
    let basis = if p["level"] == 0 {
        Level::Character(num(&q["level"])?)
    } else {
        Level::Slot(num(&q["slot"])?)
    };
    growth.quantity(n, &basis)
}

pub(super) fn fields(value: &Value, allowed: &[&str]) -> Result<()> {
    check(
        value
            .as_object()
            .is_some_and(|map| map.keys().all(|k| allowed.contains(&k.as_str()))),
    )
}

impl Cast<'_> {
    // Recovery reads the actual damage receipt. It cannot read a requested
    // amount, raw roll, negative HP or the change in ordinary HP.
    fn recover(&mut self, term: &Value, taken: u32) -> Result<Value> {
        if term["recipient"] != "caster"
            || term["basis"] != "damage_taken"
            || term["cap"] != "maximum_hp"
        {
            return Err(InvalidArtifact);
        }
        let who = key(&self.q["caster"])?;
        let a = &self.actors[who];
        let state: State = unpack(&a["state"])?;
        let mut actor: Actor = unpack(&a["actor"])?;
        actor.check(state.hp, state.maximum, &self.life.rules)?;
        check(state.target == who && !actor.dead && state.hp > 0)?;
        let amount = taken
            .checked_div(num(&term["divisor"])?)
            .ok_or(InvalidArtifact)?;
        let gain = restored_hp(state.hp, state.maximum, amount);
        self.actors[who]["state"]["hp"] = json!(state.hp + gain);
        Ok(json!({"who":who,"taken":taken,"gain":gain,"hp":state.hp+gain}))
    }
    fn consume(
        &mut self,
        branch: &Value,
        who: &str,
        n: u32,
        triggered: bool,
        critical: bool,
    ) -> Result<Value> {
        let mut result = impact(
            self.life,
            self.policy,
            &mut self.actors[who],
            who,
            &branch["pool"],
            n,
            critical,
        )?;
        if triggered {
            if let Some(term) = branch.get("recover") {
                let taken = if n == 0 {
                    0
                } else {
                    num(&result["allocation"]["taken"])?
                };
                result["recovery"] = self.recover(term, taken)?;
            }
            if let Some(term) = branch.get("next") {
                self.modifiers
                    .push(next_roll::instance(key(&self.q["cast"])?, who, term)?);
                result["grant"] = json!({"actor":who,"term":term,"source":self.q["cast"]});
            }
        }
        Ok(result)
    }
    fn strike(&mut self, p: &Value, branch: &Value, row: &Value) -> Result<Value> {
        fields(row, &["actor", "distance", "face", "damage"])?;
        let entry = &branch["entry"];
        let who = key(&row["actor"])?;
        let data = &self.actors[who];
        check(
            data["state"]["target"] == who
                && who != key(&self.q["caster"])?
                && data["actor"]["dead"] != true,
        )?;
        let range = match key(&entry["kind"])? {
            "melee" => num(&self.q["reach"])?,
            "ranged" => num(&p["feet"])?,
            _ => return Err(InvalidArtifact),
        };
        let face = num(&row["face"])?;
        check(num(&row["distance"])? <= range && (1..=20).contains(&face))?;
        let bonus: i32 = unpack(&self.q["grant"]["attack"])?;
        let ac: i32 = unpack(&data["ac"])?;
        let mut roll =
            json!({"face":face,"success":i64::from(face)+i64::from(bonus)>=i64::from(ac)});
        let (hit, critical) = resolve_face(entry, &mut roll)?;
        let mut result = json!({"who":who,"hit":hit,"critical":critical,"roll":roll});
        if hit {
            let d = &branch["pool"];
            let dice = quantity(d, p, self.q)?
                .checked_mul(if critical {
                    num(&entry["critical"])?
                } else {
                    1
                })
                .ok_or(InvalidArtifact)?;
            let amount = pool(&row["damage"], dice, num(&d["sides"])?)?;
            result["impact"] = self.consume(branch, who, amount, true, critical)?;
        } else {
            check(row.get("damage").is_none())?;
        }
        Ok(result)
    }
    fn stream(&mut self, p: &Value, ports: &Value) -> Result<Value> {
        let q = self.q;
        let caster = key(&q["caster"])?;
        let source = key(&q["cast"])?;
        let mut tick = num(&q["start"])?;
        let mut last = tick;
        let mut focus = q["concentration"].clone();
        check(focus.is_null() || key(&focus)? != source)?;
        let repeat = &ports["repeat"];
        let mut expires = None;
        if !repeat.is_null() {
            if *repeat != json!({"turn":"caster","action":"Magic","retarget":true})
                || p["concentration"] != true
            {
                return Err(InvalidArtifact);
            }
            expires = Some(
                tick.checked_add(num(&p["duration"]["rounds"])?)
                    .ok_or(InvalidRequest)?,
            );
            focus = json!(source);
        }
        let mut seen = Set::new();
        let mut trace = vec![];
        for event in list(&q["events"])? {
            let id = key(&event["id"])?;
            let actor = key(&event["actor"])?;
            let at = num(&event["tick"])?;
            check(
                at >= tick
                    && seen.insert(id)
                    && (actor == caster || self.actors[actor]["state"]["target"] == actor),
            )?;
            // If a host omits the exact boundary, never carry it past the next round.
            if at.saturating_sub(num(&q["start"])?) > 1 {
                self.modifiers.clear();
            }
            tick = at;
            if expires.is_some_and(|end| at >= end) {
                focus = Value::Null;
            }
            let value = match key(&event["kind"])? {
                "activate" => {
                    fields(
                        event,
                        &[
                            "id",
                            "tick",
                            "actor",
                            "kind",
                            "action",
                            "cast",
                            "available",
                            "strike",
                        ],
                    )?;
                    check(
                        !repeat.is_null()
                            && tick > last
                            && focus == source
                            && event["cast"] == source
                            && actor == caster
                            && event["available"] == true
                            && event["action"] == repeat["action"],
                    )?;
                    last = tick;
                    self.strike(p, &ports["attack"], &event["strike"])?
                }
                "concentration_end" => {
                    fields(event, &["id", "kind", "tick", "actor", "cast"])?;
                    check(focus == source && actor == caster && event["cast"] == source)?;
                    focus = Value::Null;
                    Value::Null
                }
                "deadline" => {
                    fields(event, &["id", "kind", "tick", "actor", "cast", "boundary"])?;
                    let term = if ports["attack"]["next"].is_object() {
                        &ports["attack"]["next"]
                    } else {
                        &ports["save"]["next"]
                    };
                    check(
                        term.is_object()
                            && event["cast"] == source
                            && at > num(&q["start"])?
                            && event["boundary"] == term["until"]
                            && event["actor"]
                                == *if term["role"] == "defender" {
                                    &q["caster"]
                                } else {
                                    &q["target"]
                                },
                    )?;
                    self.modifiers.clear();
                    Value::Null
                }
                "attack" => {
                    fields(
                        event,
                        &[
                            "id",
                            "kind",
                            "tick",
                            "actor",
                            "against",
                            "advantage",
                            "disadvantage",
                        ],
                    )?;
                    let target = key(&event["against"])?;
                    check(target == caster || self.actors[target]["state"]["target"] == target)?;
                    let mut flags = (
                        unpack(&event["advantage"])?,
                        unpack(&event["disadvantage"])?,
                    );
                    let spent = next_roll::apply(&mut self.modifiers, actor, target, &mut flags);
                    let mode = match flags {
                        (true, false) => "advantage",
                        (false, true) => "disadvantage",
                        _ => "normal",
                    };
                    json!({"mode":mode,"spent":spent})
                }
                "elapsed" => {
                    fields(event, &["id", "kind", "tick", "actor"])?;
                    Value::Null
                }
                _ => return Err(InvalidRequest),
            };
            trace.push(json!({"id":id,"result":value}));
        }
        Ok(
            json!({"concentration":focus,"expires":expires,"trace":trace,"pending":self.modifiers.len()}),
        )
    }
}

pub(super) fn validate(ports: &Value) -> Result<(bool, bool)> {
    fields(ports, &["attack", "save", "after", "repeat"])?;
    let attack = ports["attack"].is_object();
    let save = ports["save"].is_object();
    check((attack || save) && (attack && save) == (ports["after"] == "attack_resolved"))?;
    if attack {
        check(ports["attack"]["entry"].is_object() && ports["attack"]["pool"].is_object())?;
        fields(
            &ports["attack"],
            &["entry", "pool", "next", "recover", "roll"],
        )?;
    }
    if save {
        let b = &ports["save"];
        fields(
            b,
            &[
                "entry",
                "grant",
                "retry",
                "audience",
                "pool",
                "on_repeat_failure",
                "recover",
                "next",
            ],
        )?;
        fields(&b["entry"], &["ability", "subject", "scope"])?;
        if !b["pool"].is_null() {
            fields(&b["pool"], &["count", "sides", "kind", "growth", "divisor"])?;
        }
        check(b["grant"].is_object() || b["pool"].is_object())?;
        check(b["pool"].is_object() || (b.get("recover").is_none() && b.get("next").is_none()))?;
        check(
            b.get("retry").is_none() || b["grant"].is_object() && b["retry"]["event"] == "turn_end",
        )?;
        check(
            b.get("on_repeat_failure").is_none()
                || b["on_repeat_failure"] == "pool"
                    && b["retry"].is_object()
                    && b["pool"].is_object(),
        )?;
    }
    check(ports.get("repeat").is_none() || attack && !save)?;
    check(ports.get("after").is_some() == (attack && save))?;
    Ok((attack, save))
}

pub(super) fn resolve(life: &Life, policy: &Policy, p: &Value, q: &Value) -> Result<Value> {
    let ports = &p["ports"];
    let (attack, save) = validate(ports)?;
    let mut cast = Cast {
        life,
        policy,
        q,
        actors: q["actors"].clone(),
        modifiers: vec![],
    };
    let mut hits = vec![];
    if attack {
        fields(
            q,
            &[
                "action",
                "grant",
                "revision",
                "expected",
                "cast",
                "caster",
                "target",
                "distance",
                "touch",
                "start",
                "level",
                "slot",
                "ledger",
                "actors",
                "events",
                "eligible",
                "independent",
                "concentration",
                "strikes",
                "ordered",
                "area",
                "damage",
                "selected",
                "reach",
            ],
        )?;
        if ports.get("repeat").is_some() {
            let who = key(&q["caster"])?;
            check(
                q["actors"][who]["state"]["target"] == who
                    && num(&q["actors"][who]["state"]["hp"])? > 0
                    && q["actors"][who]["actor"]["dead"] != true,
            )?;
        }
        let branch = &ports["attack"];
        let rows = list(&q["strikes"])?;
        check(
            !rows.is_empty()
                && rows.len() == quantity(&branch["entry"], p, q)? as usize
                && (rows.len() == 1 || q["ordered"] == true)
                && rows[0]["actor"] == q["target"],
        )?;
        for row in rows {
            hits.push(cast.strike(p, branch, row)?);
        }
    } else {
        check(q.get("strikes").is_none())?;
    }
    let mut saves = Value::Null;
    if save {
        let branch = &ports["save"];
        let mut request = q.clone();
        request["actors"] = cast.actors.clone();
        if attack || branch["next"].is_object() {
            request["events"] = json!([]);
        }
        saves = save_grant::evaluate_terms(p, &request, branch, |who, _, amount, failed| {
            cast.consume(branch, who, amount, failed, false)
        })?;
        if !attack && branch.get("next").is_none() {
            return Ok(saves);
        }
    } else {
        check(q.get("selected").is_none() && q.get("damage").is_none() && q.get("area").is_none())?;
    }
    let mut result = cast.stream(p, ports)?;
    result["attacks"] = json!(hits);
    result["saves"] = saves;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_bound_count_grows() {
        let tier = json!({"count":1,"growth":{"basis":"character","tiers":[[1,1],[5,2]]}});
        let fixed = json!({"count":1});
        let p = json!({"level":0});
        let q = json!({"level":5});
        assert_eq!(quantity(&tier, &p, &q).unwrap(), 2);
        assert_eq!(quantity(&fixed, &p, &q).unwrap(), 1);
        assert!(quantity(&tier, &p, &json!({"level":0})).is_err());
    }
    #[test]
    fn pending_consumers_apply_to_opposite_roles_once() {
        let mut grants = vec![];
        for (id, role, mode, until) in [
            ("x", "defender", "advantage", "end_of_casters_next_turn"),
            (
                "y",
                "attacker",
                "disadvantage",
                "end_of_recipients_next_turn",
            ),
        ] {
            grants.push(
                next_roll::instance(
                    id,
                    "b",
                    &json!({"kind":"next_attack","mode":mode,"role":role,"until":until}),
                )
                .unwrap(),
            );
        }
        let mut flags = (false, false);
        assert!(next_roll::apply(&mut grants, "a", "c", &mut flags).is_empty());
        assert_eq!(next_roll::apply(&mut grants, "a", "b", &mut flags).len(), 1);
        assert_eq!(flags, (true, false));
        assert!(next_roll::apply(&mut grants, "a", "b", &mut flags).is_empty());
        assert_eq!(next_roll::apply(&mut grants, "b", "a", &mut flags).len(), 1);
        assert_eq!(flags, (true, true));
    }
    #[test]
    fn burst_has_one_bound_center() {
        let entry = json!({"subject":{"kind":"center","radius":5}});
        let mut q = json!({"target":"a","area":{"kind":"center","center":"a","members":["a","b"]},"selected":[{"actor":"b","distance":5},{"actor":"a","distance":0}]});
        assert!(outcomes::recipients(&Value::Null, &q, &entry).is_ok());
        q["area"]["center"] = json!("b");
        assert!(outcomes::recipients(&Value::Null, &q, &entry).is_err());
    }
}
