//! Offline allocation after the existing save proposal. No world mutation.
use super::{valid, Cast, Program, Proposal, Success};
use crate::{parsed_and_verified, EvaluationError, InvalidArtifact, InvalidRequest, WrongRuleset};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
type Result<T> = std::result::Result<T, EvaluationError>;
type Holds = BTreeMap<String, Vec<String>>;
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Adjustments,
    Resistance,
    Vulnerability,
}
#[derive(Deserialize)]
struct Operations {
    stages: Vec<Stage>,
    cap: usize,
    divisor: u64,
    multiplier: u64,
    immune: u64,
    minimum: i64,
    holds: Holds,
}
pub struct Policy {
    ops: Operations,
    pub(crate) digest: String,
    pub(crate) ruleset: String,
}
pub fn admit(raw: &str) -> Result<Policy> {
    let checked = parsed_and_verified(raw, &include!("allocation.in"))?;
    let step = &checked.body["decision"]["routes"][0]["steps"][0];
    if step["op"] != "allocate_damage"
        || step["order"] != serde_json::json!(["temporary_hit_points", "actual_hit_points"])
        || step["bounds"] != serde_json::json!({"lower":0,"upper":"maximum_hp"})
    {
        return Err(InvalidArtifact);
    }
    Ok(Policy {
        ops: serde_json::from_value(step.clone()).map_err(|_| InvalidArtifact)?,
        digest: checked.artifact_digest,
        ruleset: checked.body["ruleset_id"]
            .as_str()
            .ok_or(InvalidArtifact)?
            .into(),
    })
}
#[derive(Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Resistance,
    Vulnerability,
    Immunity,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Defense {
    source: String,
    kind: Kind,
    damage_type: String,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Change {
    Add(i32),
    Multiply(u32),
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    pub(crate) target: String,
    pub(crate) hp: u32,
    pub(crate) maximum: u32,
    pub(crate) temporary: u32,
    defenses: Vec<Defense>,
    adjustments: Vec<Change>,
}
#[derive(Serialize)]
struct Part {
    incoming: u32,
    adjusted: Option<u64>,
    after_resistance: Option<u64>,
    matched: BTreeSet<String>,
    reason: &'static str,
    taken: u64,
}
#[derive(Serialize)]
pub struct Allocation {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    components: BTreeMap<String, Part>,
    pub(crate) before: State,
    damage_type: String,
    incoming: u64,
    adjusted: Option<u64>,
    after_resistance: Option<u64>,
    matched: BTreeSet<String>,
    pub(crate) reason: &'static str,
    pub(crate) taken: u64,
    absorbed: u64,
    lost: u64,
    pub(crate) temporary: u64,
    pub(crate) hp: u64,
    pub(crate) excess: u64,
    pub(crate) dropped: bool,
    pub(crate) already_zero_hit: bool,
    pub(crate) holds: Holds,
}
#[derive(Serialize)]
pub struct Resolution {
    policy: String,
    pub(crate) save: Proposal,
    pub(crate) targets: BTreeMap<String, Allocation>,
}
impl Policy {
    /// Single typed amount. The fixture adapter also exercises this boundary.
    pub fn allocate(&self, s: State, kind: &str, incoming: u32) -> Result<Allocation> {
        self.apply(s, kind, incoming, false)
    }
    fn apply(&self, s: State, kind: &str, incoming: u32, prevented: bool) -> Result<Allocation> {
        let part = self.mitigate(&s, kind, incoming, prevented)?;
        self.finish(s, kind, part, BTreeMap::new())
    }
    fn mitigate(&self, s: &State, kind: &str, incoming: u32, prevented: bool) -> Result<Part> {
        if !valid(&s.target) || !valid(kind) || s.maximum == 0 || s.hp > s.maximum {
            return Err(InvalidRequest);
        }
        let mut keys = BTreeSet::new();
        let mut matched = BTreeSet::new();
        let (mut resistance, mut vulnerability, mut immune) = (0usize, 0usize, false);
        for d in &s.defenses {
            if !valid(&d.source)
                || !valid(&d.damage_type)
                || !keys.insert((&d.source, &d.kind, &d.damage_type))
            {
                return Err(InvalidRequest);
            }
            if d.damage_type != kind {
                continue;
            }
            matched.insert(d.source.clone());
            match d.kind {
                Kind::Resistance => resistance += 1,
                Kind::Vulnerability => vulnerability += 1,
                Kind::Immunity => immune = true,
            }
        }
        let p = &self.ops;
        let mut adjusted = None;
        let mut after_resistance = None;
        let mut value = u64::from(incoming);
        let reason = if prevented {
            "save_prevented"
        } else if immune {
            value = p.immune;
            "immune"
        } else {
            for stage in &p.stages {
                match stage {
                    Stage::Adjustments => {
                        let mut n = i64::from(incoming);
                        for change in &s.adjustments {
                            n = match *change {
                                Change::Add(delta) => n.checked_add(delta.into()),
                                Change::Multiply(f) => n.checked_mul(f.into()),
                            }
                            .ok_or(InvalidRequest)?;
                        }
                        value = n.max(p.minimum) as u64;
                        adjusted = Some(value);
                    }
                    Stage::Resistance => {
                        for _ in 0..resistance.min(p.cap) {
                            value /= p.divisor
                        }
                        after_resistance = Some(value);
                    }
                    Stage::Vulnerability => {
                        for _ in 0..vulnerability.min(p.cap) {
                            value = value.checked_mul(p.multiplier).ok_or(InvalidRequest)?
                        }
                    }
                }
            }
            if value == 0 {
                "numeric_zero"
            } else {
                "damage"
            }
        };
        Ok(Part {
            incoming,
            adjusted,
            after_resistance,
            matched,
            reason,
            taken: value,
        })
    }
    pub(crate) fn mixed(
        &self,
        s: State,
        kind: &str,
        amounts: &BTreeMap<String, u32>,
    ) -> Result<Allocation> {
        // Untyped adjustments lack an owner. Applying them twice is unsafe.
        if !s.adjustments.is_empty() {
            return Err(InvalidRequest);
        }
        let mut parts = BTreeMap::new();
        for (ty, n) in amounts {
            parts.insert(ty.clone(), self.mitigate(&s, ty, *n, false)?);
        }
        let taken = parts.values().map(|p| p.taken).sum();
        let reason = if taken > 0 {
            "damage"
        } else if parts.values().all(|p| p.reason == "immune") {
            "immune"
        } else {
            "numeric_zero"
        };
        let aggregate = Part {
            incoming: amounts.values().sum(),
            adjusted: None,
            after_resistance: None,
            matched: parts
                .values()
                .flat_map(|p| p.matched.iter().cloned())
                .collect(),
            reason,
            taken,
        };
        self.finish(s, kind, aggregate, parts)
    }
    fn finish(
        &self,
        s: State,
        kind: &str,
        part: Part,
        components: BTreeMap<String, Part>,
    ) -> Result<Allocation> {
        let p = &self.ops;
        let Part {
            incoming,
            adjusted,
            after_resistance,
            matched,
            reason,
            taken: value,
        } = part;
        let absorbed = value.min(s.temporary.into());
        let left = value - absorbed;
        let lost = left.min(s.hp.into());
        let hp = u64::from(s.hp) - lost;
        let temporary = u64::from(s.temporary) - absorbed;
        let already_zero_hit = s.hp == 0 && value > 0;
        let dropped = s.hp > 0 && hp == 0;
        let mut holds = Holds::new();
        if already_zero_hit {
            let mut hold = |key: &str| {
                holds.insert(key.into(), p.holds[key].clone());
            };
            if left == 0 {
                hold("fully_absorbed_damage_trigger")
            }
            let maximum = u64::from(s.maximum);
            if value >= maximum && left < maximum {
                hold("lethal_threshold_damage_basis")
            }
        }
        Ok(Allocation {
            components,
            before: s,
            damage_type: kind.into(),
            incoming: incoming.into(),
            adjusted,
            after_resistance,
            matched,
            reason,
            taken: value,
            absorbed,
            lost,
            hp,
            temporary,
            excess: left - lost,
            dropped,
            already_zero_hit,
            holds,
        })
    }

    pub fn resolve(
        &self,
        program: &Program,
        cast: Cast,
        states: Vec<State>,
        ledger: &mut BTreeSet<String>,
    ) -> Result<Resolution> {
        if self.ruleset != program.ruleset {
            return Err(WrongRuleset);
        }
        let prevented: BTreeSet<_> = cast
            .saves
            .iter()
            .filter(|s| s.success && matches!(program.step.success, Success::None))
            .map(|s| s.target.clone())
            .collect();
        let mut candidate = ledger.clone();
        let save = program.resolve(cast, &mut candidate)?;
        if states.len() != save.amounts.len() {
            return Err(InvalidRequest);
        }
        let mut targets = BTreeMap::new();
        for state in states {
            let id = state.target.clone();
            let amount = save.amounts.get(&id).ok_or(InvalidRequest)?;
            let entry = match save.components.get(&id) {
                Some(parts) => self.mixed(state, &save.damage_type, parts)?,
                None => self.apply(state, &save.damage_type, *amount, prevented.contains(&id))?,
            };
            if targets.insert(id, entry).is_some() {
                return Err(InvalidRequest);
            }
        }
        *ledger = candidate;
        Ok(Resolution {
            policy: self.digest.clone(),
            save,
            targets,
        })
    }
}

impl Allocation {
    pub(crate) fn actor(&self) -> &str {
        &self.before.target
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::damage::{Growth, Scope, Step};
    use serde_json::json;
    fn policy() -> Policy {
        Policy {
            digest: "p".into(),
            ruleset: "r".into(),
            ops: Operations {
                stages: vec![Stage::Adjustments, Stage::Resistance, Stage::Vulnerability],
                cap: 1,
                divisor: 3,
                multiplier: 4,
                immune: 0,
                minimum: 0,
                holds: Holds::new(),
            },
        }
    }
    fn state(id: &str) -> State {
        serde_json::from_value(json!({"target":id,"hp":8,"maximum":10,"temporary":2,"adjustments":[],"defenses":[{"source":"a","kind":"resistance","damage_type":"cold"},{"source":"b","kind":"vulnerability","damage_type":"cold"}]})).unwrap()
    }
    #[test]
    fn one_hit_crosses_zero_once() {
        let parts = BTreeMap::from([("cold".into(), 6), ("fire".into(), 5)]);
        let a = policy().mixed(state("t"), "cold", &parts).unwrap();
        assert_eq!((a.taken, a.absorbed, a.lost, a.excess), (13, 2, 8, 3));
        assert!(a.dropped);
    }
    #[test]
    fn graph_factors_and_conservation() {
        let p = policy();
        for n in 0..100 {
            let a = p.allocate(state("t"), "cold", n).unwrap();
            assert_eq!(a.taken, u64::from(n / 3 * 4));
            assert_eq!(a.taken, a.absorbed + a.lost + a.excess);
            assert_eq!(a.lost + a.hp, 8);
            assert_eq!(a.temporary + a.absorbed, 2);
        }
    }
    #[test]
    fn late_error_keeps_ledger_retriable() {
        let p = policy();
        let spell = Program {
            action: "a".into(),
            ruleset: "r".into(),
            digest: "s".into(),
            step: Step {
                on_failure: None,
                delayed: None,
                pools: None,
                mixed: None,
                selection: None,
                on_death: None,
                consequences: vec![],
                direct: None,
                ability: "dex".into(),
                damage_type: "cold".into(),
                base: 1,
                sides: 8,
                growth: Growth::Slot {
                    base: 1,
                    increment: 1,
                },
                scope: Scope::Simultaneous,
                success: Success::None,
            },
        };
        let cast = || {
            serde_json::from_value(json!({"id":"c","action":"a","ruleset":"r","level":{"slot":1},"targets":["x","y"],"faces":[7],"saves":[{"target":"x","success":true},{"target":"y","success":false}]})).unwrap()
        };
        let mut ledger = BTreeSet::new();
        let mut bad = state("y");
        bad.hp = 11;
        assert!(p
            .resolve(&spell, cast(), vec![state("x"), bad], &mut ledger)
            .is_err());
        assert!(ledger.is_empty());
        let result = p
            .resolve(&spell, cast(), vec![state("y"), state("x")], &mut ledger)
            .unwrap();
        assert_eq!(result.targets["x"].reason, "save_prevented");
        assert_eq!(result.targets["y"].taken, 8);
        assert!(p
            .resolve(&spell, cast(), vec![state("x"), state("y")], &mut ledger)
            .is_err());
    }
}
