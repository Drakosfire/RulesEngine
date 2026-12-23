//! A delayed instance is a receipt, never an executable rule supplied by the caller.
use super::*;

pub(super) struct Impact<'a> {
    pub life: &'a Life,
    pub sub: &'a Subscription,
    pub policy: &'a Policy,
    pub x: &'a Value,
    pub save_bonuses: &'a Value,
    pub actor: Value,
    pub source: &'a str,
    pub id: &'a str,
    pub kind: &'a str,
    pub i: usize,
    pub amount: i32,
    pub critical: bool,
    pub event: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Settlement {
    snapshot: Value,
    expected: String,
    due: Value,
    actor: Value,
    save_bonuses: Value,
    ledger: Set<String>,
    answers: Vec<Value>,
}

impl Attacks {
    pub(super) fn check_snapshot(
        &self,
        life: &Life,
        sub: &Subscription,
        policy: &Policy,
        snap: &Snapshot,
    ) -> Result<()> {
        let pins = &self.engine.selectors.plan.pins;
        if pins["subscription"] != sub.digest
            || pins["allocation"] != policy.digest
            || pins["life"] != life.digest
        {
            return Err(InvalidArtifact);
        }
        let mut holders = Set::new();
        if snap.schema != "combat_actor_snapshot_v1"
            || snap.revision == 0
            || snap.world.is_empty()
            || snap.encounter.is_empty()
            || snap.record.len() != 64
            || snap.review.len() != 64
            || snap.effects.values().any(|e| {
                !snap.actors.contains_key(&e.source)
                    || e.targets.iter().any(|t| !snap.actors.contains_key(t))
                    || (e.concentration && !holders.insert(&e.source))
            })
        {
            return Err(InvalidRequest);
        }

        Ok(())
    }
    pub(super) fn impact(
        &self,
        s: &mut Session,
        snap: &mut Snapshot,
        ended: &mut Set<String>,
        input: Impact<'_>,
    ) -> Result<Value> {
        let Impact {
            life,
            sub,
            policy,
            x,
            save_bonuses,
            actor,
            source,
            id,
            kind,
            i,
            amount,
            critical,
            mut event,
        } = input;
        let row = snap.actors.get(id).ok_or(InvalidRequest)?;
        let (Some(hp), Some(maximum)) = (row.hp, row.maximum) else {
            return Ok(hold("hp"));
        };
        let mut report = Report::default();
        let rules = &self.engine.selectors.plan;
        let defenses = rules.defenses(snap, id, row, kind, &mut report)?;
        if !report.missing.is_empty() {
            return Ok(hold("defenses"));
        }
        let batch = json!({"actors":{(id):actor},"critical":critical,"hit":{"source":source,"state":{"target":id,"hp":hp,"maximum":maximum,"temporary":row.temporary,"defenses":defenses,"adjustments":[]},"kind":kind,"incoming":amount},"request":{"tick":snap.tick.checked_add(1+i as u64).ok_or(InvalidRequest)?,"ledger":[],"effects":[],"answers":[]}});
        let out = life.resolve(sub, policy, None, &[], decode(&batch)?)?;
        rules.interruption(sub, snap, id, &out, &mut report)?;
        if !report.missing.is_empty() {
            return Ok(hold("maintenance"));
        }
        for (key, decision) in &mut report.maintenance {
            let mut end = decision["kind"] == "end";
            if decision["kind"] == "check" {
                let ability: String = decode(&decision["ability"])?;
                let Some(base) = save_bonuses[id].get(&ability) else {
                    return Ok(hold("save bonus"));
                };
                let save = self.test(
                    s,
                    snap,
                    x,
                    Test {
                        actor: id,
                        stage: "concentration",
                        target: id,
                        index: i,
                        ability: &ability,
                        base: decode(base)?,
                        dc: decode(&decision["dc"])?,
                        flags: None,
                    },
                )?;
                if save.get("status").is_some() {
                    return Ok(save);
                }
                end = save["success"] == false;
                decision["roll"] = save;
            }
            if end {
                ended.insert(key.clone());
                snap.effects.remove(key);
            }
        }
        let state = &out["life"][id];
        let row = snap.actors.get_mut(id).ok_or(InvalidRequest)?;
        row.hp = Some(decode(&state["hp"])?);
        row.temporary = decode(&state["temporary"])?;
        event["life"] = state.clone();
        event["damage"] = json!(amount);
        event["allocation"] = out["allocation"]["targets"][id].clone();
        event["maintenance"] = json!(report.maintenance);

        Ok(event)
    }

    /// The host verifies the active instance, target turn and unspent ledger.
    /// Rebuild the pool from a pinned program and bind all replies to fresh facts.
    pub fn settle(
        &self,
        life: &Life,
        sub: &Subscription,
        policy: &Policy,
        program: Option<&damage::Program>,
        mut raw: Value,
    ) -> Result<Value> {
        let input: Settlement = decode(&raw)?;
        let x = &input.snapshot;
        let mut snap: Snapshot = decode(&x["base"])?;
        self.check_snapshot(life, sub, policy, &snap)?;
        let due = &input.due;
        let source = due["id"].as_str().ok_or(InvalidRequest)?;
        let id = due["target"].as_str().ok_or(InvalidRequest)?;
        let caster = due["source"].as_str().ok_or(InvalidRequest)?;
        let cast = due["cast"].as_str().ok_or(InvalidRequest)?;
        let action = &due["action"];
        let critical: bool = decode(&due["critical"])?;
        if hash(x) != input.expected
            || x["schema"] != "combat_interactions_v1"
            || snap.ruleset != self.engine.selectors.ruleset
            || input.ledger.contains(source)
            || cast.trim().is_empty()
            || caster.trim().is_empty()
            || id.trim().is_empty()
        {
            return Err(InvalidRequest);
        }
        let row = snap.actors.get(id).ok_or(InvalidRequest)?;
        if row.waiting || input.actor["dead"] == true {
            return Ok(hold("recipient unavailable"));
        }
        if row.hp == Some(0)
            && ["stable", "dead", "successes", "failures"]
                .iter()
                .any(|k| input.actor.get(k).is_none())
        {
            return Ok(hold("prior life"));
        }
        let (term, trigger) = if let Some(spell) = program {
            if critical || spell.action() != action.as_str().ok_or(InvalidRequest)? {
                return Err(InvalidRequest);
            }
            (
                spell.delayed().ok_or(InvalidRequest)?,
                delayed::Trigger::FailedSave,
            )
        } else {
            let route = self.artifact["decision"]["routes"]
                .as_array()
                .ok_or(InvalidArtifact)?
                .iter()
                .find(|r| r["id"] == *action)
                .ok_or(InvalidRequest)?;
            (
                route["steps"][0].get("delayed").ok_or(InvalidRequest)?,
                delayed::Trigger::Hit { critical },
            )
        };
        if delayed::arm(
            term,
            &damage::Level::Slot(decode(&due["slot"])?),
            trigger,
            cast,
            caster,
            id,
            action,
        )? != *due
        {
            return Err(InvalidRequest);
        }
        raw["answers"] = Value::Null;
        let mut s = Session {
            context: hash(&json!([self.pin, raw])),
            answers: input.answers.into_iter(),
            pending: None,
        };
        let mut count: u32 = decode(&due["count"])?;
        if critical {
            let doubled = answered!(
                s,
                s.choice("later_critical_dice", &[json!(false), json!(true)])
            );
            if doubled == true {
                count = count.checked_mul(2).ok_or(InvalidRequest)?;
            }
        }
        let sides: u32 = decode(&due["sides"])?;
        let faces:Vec<u32>=decode(&answered!(s,s.ask(json!({"kind":"delayed_damage","target":id,"count":count,"sides":sides,"damage_type":due["damage_type"]}))))?;
        if faces.len() != count as usize || faces.iter().any(|n| !(1..=sides).contains(n)) {
            return Err(InvalidRequest);
        }
        let mut ended = Set::new();
        // Doubling the pool never turns this later event into a new critical hit.
        let event = self.impact(
            &mut s,
            &mut snap,
            &mut ended,
            Impact {
                life,
                sub,
                policy,
                x,
                save_bonuses: &input.save_bonuses,
                actor: input.actor,
                source,
                id,
                kind: due["damage_type"].as_str().ok_or(InvalidRequest)?,
                i: 0,
                amount: faces.iter().sum::<u32>() as i32,
                critical: false,
                event: json!({"source":source,"target":id}),
            },
        )?;
        if event.get("status").is_some() {
            return Ok(event);
        }
        if s.answers.next().is_some() {
            return Err(InvalidRequest);
        }
        Ok(
            json!({"status":"proposal","settled":source,"event":event,"ended":ended,"snapshot":input.expected,"receipt":s.context}),
        )
    }
}
