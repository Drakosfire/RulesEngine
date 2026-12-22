//! One simultaneous allocation against a set of qualified active casts.
//! Answers settle a private candidate. Only a complete proposal is committable.
use super::{reconstruct, Encounter, Event, Frame, Map, Program, Result, Set};
use crate::{
    damage::{
        self,
        allocation::{Allocation, Policy, State},
    },
    hex_sha256, parsed_and_verified, InvalidArtifact, InvalidRequest, WrongRuleset,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Deserialize)]
struct Formula {
    minimum: u64,
    maximum: u64,
    divisor: u64,
}
impl Formula {
    fn dc(&self, taken: u64) -> u64 {
        (taken / self.divisor).clamp(self.minimum, self.maximum)
    }
}
#[derive(Deserialize)]
struct Trigger {
    kind: String,
    event: String,
}
#[derive(Deserialize)]
struct Rules {
    programs: Map<String, Trigger>,
    allocation: String,
    ability: String,
    dc: Formula,
    interrupts: Set<String>,
    failure: String,
}
pub struct Subscription {
    rules: Rules,
    ruleset: String,
    digest: String,
}
pub fn admit(raw: &str) -> Result<Subscription> {
    let a = parsed_and_verified(raw, &include!("subscriptions.in"))?;
    let op = &a.body["decision"]["routes"][0]["steps"][0];
    if op["op"] != "damage_subscriptions" {
        return Err(InvalidArtifact);
    }
    Ok(Subscription {
        rules: serde_json::from_value(op.clone()).map_err(|_| InvalidArtifact)?,
        ruleset: a.body["ruleset_id"].as_str().ok_or(InvalidArtifact)?.into(),
        digest: a.artifact_digest,
    })
}

#[derive(Deserialize, Serialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Terminal {
    UnconsciousAtZero,
    Dead,
    Incapacitated,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Answer {
    Total(i32),
    Success(bool),
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reply {
    id: String,
    answer: Answer,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    tick: u64,
    effects: Vec<Encounter>,
    #[serde(default)]
    terminal: Map<String, Terminal>,
    answers: Vec<Reply>,
    ledger: Set<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    source: String,
    kind: String,
    incoming: u32,
    state: State,
}

struct Active<'a> {
    program: &'a Program,
    owner: String,
    frame: Frame,
    trace: Vec<Value>,
    status: Value,
}
impl Active<'_> {
    fn end(&mut self) -> Result<()> {
        self.frame.end(&self.program.policy, &mut self.trace)
    }
    fn event(&mut self, who: &str, kind: &str, outcome: Option<bool>) -> Result<()> {
        let e = Event {
            kind: kind.into(),
            tick: self.frame.tick,
            target: Some(who.into()),
            result: outcome.map(|s| {
                if s {
                    "success".into()
                } else {
                    "failure".into()
                }
            }),
            voluntary: false,
            traits: None,
        };
        let (frame, proof) = self
            .frame
            .apply_event(&self.program.policy, &self.owner, &e)?;
        self.trace.extend(proof);
        self.frame = frame;
        Ok(())
    }
}
struct Pending {
    context: String,
    replies: Map<String, Answer>,
    prompts: Map<String, Value>,
    holds: Vec<Value>,
}
impl Pending {
    fn ask(&mut self, cast: &str, actor: &str, request: Value) -> Option<Answer> {
        let id = hex_sha256(
            json!([self.context, cast, actor, request])
                .to_string()
                .as_bytes(),
        );
        if let Some(reply) = self.replies.remove(&id) {
            return Some(reply);
        }
        self.prompts
            .insert(id, json!({"cast":cast,"actor":actor,"request":request}));
        None
    }
    fn hold(&mut self, cast: &str, actor: &str, reason: &str) {
        self.holds
            .push(json!({"cast":cast,"actor":actor,"reason":reason}));
    }
}

impl Rules {
    fn holder(
        &self,
        cast: &str,
        active: &mut Active<'_>,
        hit: &Allocation,
        terminal: Option<Terminal>,
        pending: &mut Pending,
    ) -> Result<()> {
        let actor = &active.owner;
        let dc = self.dc.dc(hit.taken);
        if let Some(state) = terminal {
            let (cause, status) = match state {
                Terminal::Dead => ("dies", "ended_by_death"),
                Terminal::UnconsciousAtZero | Terminal::Incapacitated => {
                    ("incapacitated", "ended_by_incapacitated")
                }
            };
            if !self.interrupts.contains(cause) {
                return Err(InvalidArtifact);
            }
            active.status = json!({"concentration":status,"damage_save_if_resolved_dc":dc,"damage_save_timing":"unspecified"});
            return active.end();
        }
        if hit.reason == "numeric_zero" {
            pending.hold(cast, actor, "zero_adjusted_damage_trigger");
            active.status =
                json!({"concentration":"needs_ruling","reason":"zero_adjusted_damage_trigger"});
        } else if hit.taken == 0 {
            active.status = json!({"concentration":"maintained","save_dc":null});
        } else if hit.hp == 0 {
            pending.hold(cast, actor, "terminal_state_required");
            active.status =
                json!({"concentration":"needs_ruling","reason":"terminal_state_required"});
        } else {
            let answer = pending.ask(
                cast,
                actor,
                json!({"kind":"maintenance","ability":self.ability,"dc":dc,"damage":hit.taken}),
            );
            let state = match answer {
                None => "awaiting_save",
                Some(Answer::Total(n)) if i64::from(n) >= dc as i64 => "maintained",
                Some(Answer::Total(_)) => {
                    if self.failure != "end_maintenance" {
                        return Err(InvalidArtifact);
                    }
                    active.end()?;
                    "ended_by_failed_save"
                }
                _ => return Err(InvalidRequest),
            };
            active.status = json!({"concentration":state,"save_dc":dc});
        }
        Ok(())
    }
    fn recipient(
        &self,
        cast: &str,
        active: &mut Active<'_>,
        actor: &str,
        hit: &Allocation,
        pending: &mut Pending,
    ) -> Result<()> {
        let Some(r) = active.frame.targets.get(actor) else {
            return Ok(());
        };
        if r.owned.is_empty() {
            return Ok(());
        }
        if hit.reason == "numeric_zero" {
            pending.hold(cast, actor, "zero_adjusted_damage_trigger");
            return Ok(());
        }
        if hit.taken == 0 {
            return Ok(());
        }
        let trigger = &self.programs[&active.program.digest];
        if trigger.kind == "stop" {
            return active.event(actor, &trigger.event, None);
        }
        // A repeat can end its parent. Offer one decision at a time per
        // cast so a later answer never invalidates an earlier reply.
        if pending.prompts.values().any(|v| v["cast"] == cast)
            || pending.holds.iter().any(|v| v["cast"] == cast)
        {
            return Ok(());
        }
        let Some(key) = &r.pending else { return Ok(()) };
        let stage = active
            .program
            .policy
            .stages
            .get(key)
            .ok_or(InvalidArtifact)?;
        if !stage
            .boundaries
            .iter()
            .any(|b| b.owner == "recipient" && b.event == trigger.event)
        {
            return Ok(());
        }
        let answer=pending.ask(cast,actor,json!({"kind":"repeat","ability":stage.ability,"advantage":stage.advantage.as_ref()==Some(&trigger.event)}));
        match answer {
            None => Ok(()),
            Some(Answer::Success(success)) => active.event(actor, &trigger.event, Some(success)),
            _ => Err(InvalidRequest),
        }
    }
}

impl Subscription {
    pub fn spell(
        &self,
        policy: &Policy,
        damage: &damage::Program,
        effects: &[Program],
        req: Request,
        cast: damage::Cast,
        states: Vec<State>,
    ) -> Result<Value> {
        let mut ledger = req.ledger.clone();
        let result = policy.resolve(damage, cast, states, &mut ledger)?;
        let mut proposal = self.dispatch(
            policy,
            effects,
            req,
            &result.save.cast,
            &result.targets,
            None,
        )?;
        proposal["allocation"] = json!(result);
        Ok(proposal)
    }
    pub fn fixture(
        &self,
        policy: &Policy,
        effects: &[Program],
        req: Request,
        f: Fixture,
    ) -> Result<Value> {
        let hit = policy.allocate(f.state, &f.kind, f.incoming)?;
        let hits = Map::from([(hit.actor().to_owned(), hit)]);
        let mut proposal = self.dispatch(policy, effects, req, &f.source, &hits, None)?;
        proposal["allocation"] = json!({"targets":hits});
        Ok(proposal)
    }
    fn dispatch(
        &self,
        policy: &Policy,
        programs: &[Program],
        req: Request,
        source: &str,
        hits: &Map<String, Allocation>,
        maximum_death: Option<&str>,
    ) -> Result<Value> {
        if policy.digest != self.rules.allocation || policy.ruleset != self.ruleset {
            return Err(WrongRuleset);
        }
        if source.trim().is_empty()
            || req.ledger.contains(source)
            || req.tick == 0
            || req.effects.len() > 32
        {
            return Err(InvalidRequest);
        }
        let mut owners = Set::new();
        let mut casts = Set::new();
        let mut active = Map::new();
        for input in &req.effects {
            let program = programs
                .iter()
                .find(|p| p.action == input.action)
                .ok_or(InvalidRequest)?;
            if program.ruleset != self.ruleset
                || !self.rules.programs.contains_key(&program.digest)
                || input.cast == source
                || !casts.insert(&input.cast)
            {
                return Err(InvalidRequest);
            }
            let (mut frame, _, _) = reconstruct(program, input)?;
            if req.tick <= frame.tick {
                return Err(InvalidRequest);
            }
            if !frame.maintained {
                continue;
            }
            if !owners.insert(input.owner.clone()) {
                return Err(InvalidRequest);
            }
            frame.tick = req.tick;
            active.insert(
                input.cast.clone(),
                Active {
                    program,
                    owner: input.owner.clone(),
                    frame,
                    trace: vec![],
                    status: Value::Null,
                },
            );
        }
        // The input must already be settled before this occurrence.
        for effect in active.values() {
            if owners.iter().any(|id| {
                effect.frame.targets.get(id).is_some_and(|r| {
                    !r.active
                        .is_disjoint(&effect.program.policy.maintenance.breaks)
                })
            }) {
                return Err(InvalidRequest);
            }
        }
        for (key, state) in &req.terminal {
            let hit = hits.get(key).ok_or(InvalidRequest)?;
            if hit.taken == 0 || (hit.hp != 0 && !matches!(state, Terminal::Incapacitated)) {
                return Err(InvalidRequest);
            }
        }
        let context = hex_sha256(
            json!([
                self.digest,
                source,
                req.tick,
                hits,
                req.effects,
                req.terminal
            ])
            .to_string()
            .as_bytes(),
        );
        let context = match maximum_death {
            None => context,
            Some(actor) => hex_sha256(
                json!([context, "maximum_zero", actor])
                    .to_string()
                    .as_bytes(),
            ),
        };
        let mut pending = Pending {
            context,
            replies: Map::new(),
            prompts: Map::new(),
            holds: vec![],
        };
        for reply in req.answers {
            if pending.replies.insert(reply.id, reply.answer).is_some() {
                return Err(InvalidRequest);
            }
        }
        // Allocation rulings are independent of any maintained cast.
        for (actor, hit) in hits {
            if !hit.holds.is_empty() {
                pending
                    .holds
                    .push(json!({"actor":actor,"allocation":hit.holds}));
            }
        }
        let mut frames = Map::new();
        for (cast, mut effect) in active {
            if maximum_death == Some(effect.owner.as_str()) {
                if !self.rules.interrupts.contains("dies") {
                    return Err(InvalidArtifact);
                }
                effect.status = json!({"concentration":"ended_by_death"});
                effect.end()?;
            } else if let Some(hit) = hits.get(&effect.owner) {
                let terminal = req.terminal.get(&effect.owner).copied();
                self.rules
                    .holder(&cast, &mut effect, hit, terminal, &mut pending)?;
            }
            for (id, hit) in hits {
                if !effect.frame.maintained {
                    break;
                }
                self.rules
                    .recipient(&cast, &mut effect, id, hit, &mut pending)?;
            }
            if !effect.frame.maintained {
                pending.prompts.retain(|_, v| v["cast"] != cast);
                pending.holds.retain(|v| v["cast"] != cast);
            }
            frames.insert(cast,json!({"owner":effect.owner,"status":effect.status,"frame":effect.frame,"trace":effect.trace,"program":effect.program.digest}));
        }
        if !pending.replies.is_empty() {
            return Err(InvalidRequest);
        }
        let settled = pending.holds.is_empty() && pending.prompts.is_empty();
        let mut ledger = req.ledger;
        if settled {
            ledger.insert(source.into());
        }
        Ok(
            json!({"source":source,"tick":req.tick,"subscription":self.digest,"effects":frames,"pending":pending.prompts,"holds":pending.holds,"settled":settled,"ledger":ledger}),
        )
    }
}

pub mod life;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formula_uses_compiled_values() {
        let dc = Formula {
            minimum: 4,
            maximum: 21,
            divisor: 3,
        };
        assert_eq!([1, 26, 100].map(|n| dc.dc(n)), [4, 8, 21]);
    }
    #[test]
    fn prompt_bound_to_occurrence_cast_and_recipient() {
        let mut p = Pending {
            context: "first".into(),
            replies: Map::new(),
            prompts: Map::new(),
            holds: vec![],
        };
        for (cast, actor) in [("a", "x"), ("b", "x"), ("a", "y")] {
            assert!(p.ask(cast, actor, json!({"dc":10})).is_none());
        }
        p.context = "next".into();
        p.ask("a", "x", json!({"dc":10}));
        assert_eq!(p.prompts.len(), 4);
    }
}
