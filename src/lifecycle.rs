//! Pure offline effects for an already admitted cast. Each transition works on
//! a private candidate frame. No rule observes another rule's pending writes.
use super::{parsed_and_verified, EvaluationError, InvalidArtifact, InvalidRequest, WrongRuleset};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap as Map, BTreeSet as Set};
type Result<T> = std::result::Result<T, EvaluationError>;

#[derive(Deserialize)]
struct Policy {
    entry: String,
    stages: Map<String, Stage>,
    maintenance: Maintenance,
    implies: Map<String, Implication>,
    stops: Map<String, String>,
    proof: Map<String, Vec<String>>,
}
#[derive(Deserialize)]
struct Maintenance {
    mode: String,
    rule: String,
    breaks: Set<String>,
    evidence: String,
}
#[derive(Deserialize)]
struct Implication {
    rule: String,
    grants: Map<String, String>,
    evidence: String,
}
#[derive(Deserialize)]
struct Exception {
    rule: String,
    any: Vec<String>,
}
#[derive(Deserialize)]
struct Stage {
    ability: String,
    voluntary: String,
    exceptions: Vec<Exception>,
    grants: Set<String>,
    lifetime: String,
    success: String,
    next: Option<String>,
    boundaries: Vec<Boundary>,
    advantage: Option<String>,
    self_release_blocks: Set<String>,
}
#[derive(Deserialize, Serialize)]
struct Boundary {
    event: String,
    owner: String,
    occurrence: String,
}

pub struct Program {
    digest: String,
    ruleset: String,
    action: String,
    policy: Policy,
}
pub fn admit(raw: &str) -> Result<Program> {
    let verified = parsed_and_verified(raw, &include!("lifecycle.in"))?;
    let body = verified.body;
    let p: Policy = serde_json::from_value(body["decision"]["lifecycle"].clone())
        .map_err(|_| InvalidArtifact)?;
    if p.stages.is_empty()
        || p.stages.len() > 16
        || !p.stages.contains_key(&p.entry)
        || p.proof.values().any(|ids| {
            ids.is_empty()
                || ids
                    .iter()
                    .any(|id| body["evidence"]["units"].get(id).is_none())
        })
    {
        return Err(InvalidArtifact);
    }
    Ok(Program {
        digest: verified.artifact_digest,
        ruleset: body["ruleset_id"].as_str().ok_or(InvalidArtifact)?.into(),
        action: body["rule_id"].as_str().ok_or(InvalidArtifact)?.into(),
        policy: p,
    })
}

/// Input orders legal, prequalified occurrences. The caller owns geometry,
/// actual time, action eligibility and results of rolls.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Encounter {
    ruleset: String,
    action: String,
    cast: String,
    owner: String,
    targets: Map<String, Set<String>>,
    events: Vec<Event>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Event {
    tick: u64,
    kind: String,
    target: Option<String>,
    result: Option<String>,
    #[serde(default)]
    voluntary: bool,
    traits: Option<Map<String, bool>>,
}
impl Event {
    fn plain(&self) -> bool {
        self.result.is_none() && !self.voluntary && self.traits.is_none()
    }
}

#[derive(Clone, Serialize, Default)]
struct Recipient {
    phase: &'static str,
    external: Set<String>,
    owned: Set<String>,
    retained: Set<String>,
    active: Set<String>,
    blocked: Set<String>,
    pending: Option<String>,
}
impl Recipient {
    fn release(&mut self, phase: &'static str) {
        self.owned.clear();
        self.pending = None;
        self.blocked.clear();
        self.phase = phase;
    }
    fn derive(&mut self, p: &Policy, trace: &mut Vec<Value>) -> Result<()> {
        let mut seen = Set::new();
        let mut stack: Vec<_> = self
            .external
            .iter()
            .chain(&self.owned)
            .chain(&self.retained)
            .cloned()
            .collect();
        while let Some(c) = stack.pop() {
            if !seen.insert(c.clone()) {
                continue;
            }
            if seen.len() > 128 {
                return Err(InvalidRequest);
            }
            if let Some(link) = p.implies.get(&c) {
                for (child, lifetime) in &link.grants {
                    if lifetime == "independent" {
                        self.retained.insert(child.clone());
                    }
                    stack.push(child.clone());
                }
                trace.push(json!({"derive":link.rule,"source":link.evidence,"from":c,"grants":link.grants}));
            }
        }
        self.active = seen;
        Ok(())
    }
}

#[derive(Clone, Serialize)]
struct Frame {
    maintained: bool,
    targets: Map<String, Recipient>,
    tick: u64,
}

impl Frame {
    fn end(&mut self, p: &Policy, trace: &mut Vec<Value>) -> Result<()> {
        self.maintained = false;
        for (id, r) in &mut self.targets {
            if !r.owned.is_empty() || r.pending.is_some() || r.phase == "unspecified" {
                trace.push(json!({"revoke":id,"owned":r.owned,"cancel":r.pending,"rule":p.maintenance.rule}));
                r.release("ended");
                r.derive(p, trace)?;
            }
        }
        Ok(())
    }

    fn transition(&self, p: &Policy, owner: &str, event: &Event) -> Result<(Self, Vec<Value>)> {
        if !self.maintained || event.tick <= self.tick {
            return Err(InvalidRequest);
        }
        self.apply_event(p, owner, event)
    }

    // The grouped allocation boundary validates the tick once for all recipients.
    fn apply_event(&self, p: &Policy, owner: &str, event: &Event) -> Result<(Self, Vec<Value>)> {
        let mut after = self.clone();
        after.tick = event.tick;
        let mut trace = Vec::new();
        if event.kind == "end_maintenance" {
            if event.target.is_some() || !event.plain() {
                return Err(InvalidRequest);
            }
            after.end(p, &mut trace)?;
            return Ok((after, trace));
        }
        let target = event.target.as_ref().ok_or(InvalidRequest)?;
        let r = after.targets.get_mut(target).ok_or(InvalidRequest)?;
        if let Some(stop) = p.stops.get(&event.kind) {
            if r.owned.is_empty() || !event.plain() {
                return Err(InvalidRequest);
            }
            trace.push(json!({"rule":stop,"revoke":target,"owned":r.owned,"cancel":r.pending}));
            r.release("ended");
        } else {
            let key = if event.kind == "enter" {
                if r.phase != "not_resolved" {
                    return Err(InvalidRequest);
                }
                p.entry.clone()
            } else {
                let key = r.pending.clone().ok_or(InvalidRequest)?;
                if !p
                    .stages
                    .get(&key)
                    .ok_or(InvalidArtifact)?
                    .boundaries
                    .iter()
                    .any(|b| b.owner == "recipient" && b.event == event.kind)
                {
                    return Err(InvalidRequest);
                }
                key
            };
            let stage = p.stages.get(&key).ok_or(InvalidArtifact)?;
            let mut exception = None;
            for x in &stage.exceptions {
                let traits = event.traits.as_ref().ok_or(InvalidRequest)?;
                for flag in &x.any {
                    if *traits.get(flag).ok_or(InvalidRequest)? {
                        exception = Some(&x.rule);
                    }
                }
            }
            let success = if exception.is_some() {
                if event.result.is_some() {
                    return Err(InvalidRequest);
                }
                true
            } else if event.voluntary {
                if event.result.is_some() {
                    return Err(InvalidRequest);
                }
                false
            } else {
                match event.result.as_deref() {
                    Some("success") => true,
                    Some("failure") => false,
                    _ => return Err(InvalidRequest),
                }
            };
            let choice = (event.voluntary && exception.is_none()).then_some(&stage.voluntary);
            trace.push(json!({"rule":key,"ability":stage.ability,"advantage":stage.advantage.as_ref()==Some(&event.kind),
         "automatic":exception,"voluntary":choice,"success":success,"rolled":event.result.is_some()}));
            if success {
                match stage.success.as_str() {
                    "cast" => {
                        after.end(p, &mut trace)?;
                        return Ok((after, trace));
                    }
                    "target" => r.release("ended"),
                    "unspecified" => r.release("unspecified"),
                    "no_grant" => r.release(if exception.is_some() {
                        "automatic_success"
                    } else {
                        "initial_success"
                    }),
                    _ => return Err(InvalidArtifact),
                }
            } else {
                if stage.lifetime != "retain" {
                    if r.phase == "pending" {
                        r.release("transition")
                    }
                    r.owned.extend(stage.grants.clone());
                    r.blocked.extend(stage.self_release_blocks.clone());
                    trace.push(json!({"grant":stage.grants,"source":key,"holder":target,"lifetime":stage.lifetime}));
                }
                r.phase = if stage.lifetime == "until_followup" {
                    "pending"
                } else {
                    "sustained"
                };
                r.pending = if stage.lifetime == "retain" {
                    Some(key)
                } else {
                    stage.next.clone()
                };
                if let Some(next) = &r.pending {
                    let rule = p.stages.get(next).ok_or(InvalidArtifact)?;
                    trace.push(json!({"subscribe":next,"target":target,"on":rule.boundaries,"advantage":rule.advantage,"ability":rule.ability}));
                }
            }
        }
        r.derive(p, &mut trace)?;
        // Resolve the interruption against the candidate, before revocation.
        // It remains latched even if removing the grant removes its cause.
        if let Some(holder) = after.targets.get(owner) {
            if let Some(cause) = holder.active.intersection(&p.maintenance.breaks).next() {
                trace.push(json!({"interrupt":p.maintenance.mode,"holder":owner,"cause":cause,"rule":p.maintenance.rule,"source":p.maintenance.evidence}));
                after.end(p, &mut trace)?;
            }
        }
        Ok((after, trace))
    }
}

/// Replay returns proposed snapshots, with ownership keyed by cast and target.
/// No partial history is returned on an invalid event.
pub fn replay(program: &Program, input: &Encounter) -> Result<Value> {
    let (frame, initial, trace) = reconstruct(program, input)?;
    let p = &program.policy;
    Ok(
        json!({"artifact":program.digest,"cast":input.cast,"owner":input.owner,"initial":initial,"trace":trace,"proposal":frame,"sources":p.proof}),
    )
}

pub mod subscriptions;

fn reconstruct(program: &Program, input: &Encounter) -> Result<(Frame, Vec<Value>, Vec<Value>)> {
    if input.ruleset != program.ruleset {
        return Err(WrongRuleset);
    }
    if input.action != program.action
        || input.events.is_empty()
        || input.events.len() > 128
        || input.targets.is_empty()
        || input.targets.len() > 32
        || input.owner.is_empty()
        || input.cast.is_empty()
    {
        return Err(InvalidRequest);
    }
    let p = &program.policy;
    let mut frame = Frame {
        maintained: true,
        targets: Map::new(),
        tick: 0,
    };
    let mut initial = Vec::new();
    for (id, external) in &input.targets {
        if id.is_empty() || external.len() > 32 {
            return Err(InvalidRequest);
        }
        let mut r = Recipient {
            external: external.clone(),
            phase: "not_resolved",
            ..Recipient::default()
        };
        r.derive(p, &mut initial)?;
        frame.targets.insert(id.clone(), r);
    }
    let mut trace = Vec::new();
    for event in &input.events {
        let (next, proof) = frame.transition(p, &input.owner, event)?;
        trace.push(json!({"event":event,"proof":proof,"proposal":next}));
        frame = next;
    }
    Ok((frame, initial, trace))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn policy() -> Policy {
        serde_json::from_value(json!({
          "entry":"a","maintenance":{"mode":"bond","rule":"l","breaks":["x"],"evidence":"m"},
          "stages":{"a":{"ability":"z","voluntary":"v","exceptions":[],"grants":["x"],
           "lifetime":"effect","success":"no_grant","boundaries":[],"self_release_blocks":[]}},
          "implies":{},"stops":{},"proof":{}
        }))
        .unwrap()
    }
    fn frame() -> Frame {
        Frame {
            maintained: true,
            tick: 0,
            targets: Map::from([(
                "p".into(),
                Recipient {
                    phase: "not_resolved",
                    external: Set::from(["other".into()]),
                    ..Recipient::default()
                },
            )]),
        }
    }
    fn event() -> Event {
        serde_json::from_value(json!({"tick":1,"kind":"enter","target":"p","result":"failure"}))
            .unwrap()
    }
    #[test]
    fn ownership_controls_interrupt_and_cleanup() {
        let original = frame();
        let p = policy();
        let (after, _) = original.transition(&p, "p", &event()).unwrap();
        assert!(!after.maintained);
        assert_eq!(after.targets["p"].active, Set::from(["other".into()]));
        assert!(original.maintained && original.targets["p"].owned.is_empty());
        assert!(after.transition(&p, "p", &event()).is_err());
        let (different, _) = original.transition(&p, "q", &event()).unwrap();
        assert!(different.maintained && different.targets["p"].owned.contains("x"));
    }
    #[test]
    fn rejects_ambiguous_input_and_replay() {
        let mut bad = event();
        bad.voluntary = true;
        let p = policy();
        assert!(frame().transition(&p, "q", &bad).is_err());
        let (after, _) = frame().transition(&p, "q", &event()).unwrap();
        assert!(after.transition(&p, "q", &event()).is_err());
    }
    #[test]
    fn external_derivation_survives_grant_release() {
        let mut p = policy();
        p.implies.insert(
            "other".into(),
            Implication {
                rule: "u".into(),
                evidence: "w".into(),
                grants: Map::from([
                    ("d".into(), "source".into()),
                    ("e".into(), "independent".into()),
                ]),
            },
        );
        let (after, _) = frame().transition(&p, "p", &event()).unwrap();
        assert_eq!(
            after.targets["p"].active,
            Set::from(["other".into(), "d".into(), "e".into()])
        );
        assert!(after.targets["p"].retained.contains("e"));
    }
}
