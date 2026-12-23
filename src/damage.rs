//! Offline resolution of an already-qualified simultaneous damage event.
mod consequences;
use super::{parsed_and_verified, EvaluationError, InvalidArtifact, InvalidRequest, WrongRuleset};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(tag = "basis", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Growth {
    Fixed { base: u32 },
    Slot { base: u32, increment: u32 },
    Character { tiers: Vec<(u32, u32)> },
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Success {
    None,
    Floor { divisor: u32 },
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Scope {
    One,
    Simultaneous,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Selection {
    base_slot: u32,
    base_secondary_count: u32,
    extra_secondary_per_slot: u32,
    first_range_feet: u32,
    secondary_from_first_feet: u32,
    target_kinds: Vec<String>,
    first_visible_required: bool,
    unique_targets: bool,
}
impl Selection {
    pub(crate) fn limit(&self, level: &Level) -> Result<u32, EvaluationError> {
        let Level::Slot(slot) = level else {
            return Err(InvalidRequest);
        };
        if self.first_range_feet == 0
            || self.secondary_from_first_feet == 0
            || !self.unique_targets
            || !self.target_kinds.iter().any(|k| k == "creature")
        {
            return Err(InvalidArtifact);
        }
        slot.checked_sub(self.base_slot)
            .and_then(|n| n.checked_mul(self.extra_secondary_per_slot))
            .and_then(|n| n.checked_add(self.base_secondary_count))
            .and_then(|n| n.checked_add(1))
            .ok_or(InvalidRequest)
    }
}
#[derive(Deserialize)]
struct Mixed {
    types: [String; 2],
    fraction: String,
    allocation: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Component {
    #[serde(rename = "type")]
    kind: String,
    base: u32,
    sides: u32,
    increment: u32,
}
#[derive(Serialize, Clone)]
pub(crate) struct RollPool {
    #[serde(rename = "type")]
    kind: String,
    count: u32,
    sides: u32,
}
#[derive(Deserialize)]
struct Step {
    delayed: Option<serde_json::Value>,
    on_failure: Option<serde_json::Value>,
    pools: Option<[Component; 2]>,
    mixed: Option<Mixed>,
    selection: Option<Selection>,
    on_death: Option<consequences::DeathMarker>,
    #[serde(default)]
    consequences: Vec<consequences::Rule>,
    direct: Option<Direct>,

    ability: String,
    damage_type: String,
    base: u32,
    sides: u32,
    growth: Growth,
    scope: Scope,
    success: Success,
}
pub struct Program {
    action: String,
    ruleset: String,
    pub(crate) digest: String,
    step: Step,
}

pub fn admit(text: &str) -> Result<Program, EvaluationError> {
    admit_with_pins(text, &include!("damage.in"))
}
pub(crate) fn admit_with_pins(text: &str, pins: &[&str]) -> Result<Program, EvaluationError> {
    let rule = parsed_and_verified(text, pins)?;
    let body = &rule.body;
    let step = &body["decision"]["routes"][0]["steps"][0];
    if step["op"] != "save_damage" {
        return Err(InvalidArtifact);
    }
    Ok(Program {
        action: body["rule_id"].as_str().ok_or(InvalidArtifact)?.into(),
        ruleset: body["ruleset_id"].as_str().ok_or(InvalidArtifact)?.into(),
        digest: rule.artifact_digest,
        step: serde_json::from_value(step.clone()).map_err(|_| InvalidArtifact)?,
    })
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Slot(u32),
    Character(u32),
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Save {
    target: String,
    success: bool,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cast {
    id: String,
    action: String,
    ruleset: String,
    level: Level,
    pub(crate) targets: Vec<String>,
    saves: Vec<Save>,
    faces: Vec<u32>,
}
#[derive(Serialize)]
pub struct Proposal {
    pub(crate) cast: String,
    artifact: String,
    ability: String,
    damage_type: String,
    total: u32,
    amounts: BTreeMap<String, u32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    components: BTreeMap<String, BTreeMap<String, u32>>,
}
pub(crate) fn quoted_pools(
    spec: &serde_json::Value,
    level: &serde_json::Value,
) -> Result<Option<Vec<RollPool>>, EvaluationError> {
    let step: Step = serde_json::from_value(spec.clone()).map_err(|_| InvalidArtifact)?;
    if step.pools.is_none() {
        return Ok(None);
    }
    step.roll_pools(&serde_json::from_value(level.clone()).map_err(|_| InvalidRequest)?)
        .map(Some)
}
impl Step {
    fn roll_pools(&self, level: &Level) -> Result<Vec<RollPool>, EvaluationError> {
        let count = self.dice(level)?;
        let Some(components) = &self.pools else {
            let types = self
                .mixed
                .as_ref()
                .map(|m| m.types.as_slice())
                .unwrap_or(std::slice::from_ref(&self.damage_type));
            return Ok(types
                .iter()
                .map(|kind| RollPool {
                    kind: kind.clone(),
                    count,
                    sides: self.sides,
                })
                .collect());
        };
        let (Some(m), Growth::Slot { base, increment }) = (&self.mixed, &self.growth) else {
            return Err(InvalidArtifact);
        };
        if components[0].base != self.base
            || components[0].sides != self.sides
            || components[0].increment != *increment
        {
            return Err(InvalidArtifact);
        }
        components
            .iter()
            .zip(&m.types)
            .map(|(pool, kind)| {
                if pool.kind != *kind
                    || !(2..=100).contains(&pool.sides)
                    || !(1..=100).contains(&pool.base)
                    || pool.increment > 100
                {
                    return Err(InvalidArtifact);
                }
                let growth = Growth::Slot {
                    base: *base,
                    increment: pool.increment,
                };
                Ok(RollPool {
                    kind: kind.clone(),
                    count: growth.quantity(pool.base, level)?,
                    sides: pool.sides,
                })
            })
            .collect()
    }
    fn dice(&self, level: &Level) -> Result<u32, EvaluationError> {
        self.growth.quantity(self.base, level)
    }
}
impl Growth {
    pub(crate) fn quantity(&self, initial: u32, level: &Level) -> Result<u32, EvaluationError> {
        match (self, level) {
            (Growth::Fixed { base }, Level::Slot(n))
                if *base > 0 && n >= base && *n <= 9 && initial > 0 =>
            {
                Ok(initial)
            }
            (Growth::Slot { base, increment }, Level::Slot(n)) if n >= base && *n <= 9 => {
                Ok(initial + (n - base) * increment)
            }
            (Growth::Character { tiers }, Level::Character(n)) if (1..=20).contains(n) => tiers
                .iter()
                .rev()
                .find(|(min, _)| min <= n)
                .map(|(_, dice)| *dice)
                .ok_or(InvalidRequest),
            _ => Err(InvalidRequest),
        }
    }
}
fn valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 256 && id.trim() == id
}

impl Cast {
    pub(crate) fn prevented(&self, id: &str, p: &Program) -> bool {
        matches!(p.step.success, Success::None)
            && self
                .saves
                .iter()
                .any(|save| save.target == id && save.success)
    }
}
impl Program {
    pub(crate) fn kinds(&self) -> &[String] {
        match &self.step.mixed {
            Some(m) => &m.types,
            None => std::slice::from_ref(&self.step.damage_type),
        }
    }

    /// Caller persists the returned proposal and candidate ledger together.
    pub fn resolve(
        &self,
        cast: Cast,
        ledger: &mut BTreeSet<String>,
    ) -> Result<Proposal, EvaluationError> {
        let step = &self.step;
        if let Some(rule) = &step.selection {
            if cast.targets.len() > rule.limit(&cast.level)? as usize {
                return Err(InvalidRequest);
            }
        }
        if cast.ruleset != self.ruleset {
            return Err(WrongRuleset);
        }
        if let Some(m) = &step.mixed {
            if m.fraction != "each_type"
                || m.allocation != "one_event"
                || m.types[0] == m.types[1]
                || m.types.iter().any(|k| !valid(k))
                || !matches!(step.success, Success::Floor { divisor: 2 })
            {
                return Err(InvalidArtifact);
            }
        }
        let pools = step.roll_pools(&cast.level)?;
        let mut faces = cast.faces.as_slice();
        let mut totals = Vec::new();
        for pool in pools {
            let (part, rest) = faces
                .split_at_checked(pool.count as usize)
                .ok_or(InvalidRequest)?;
            if part.is_empty() || part.iter().any(|n| *n == 0 || *n > pool.sides) {
                return Err(InvalidRequest);
            }
            totals.push(part.iter().sum::<u32>());
            faces = rest;
        }
        if !valid(&cast.id)
            || ledger.contains(&cast.id)
            || cast.action != self.action
            || cast.targets.is_empty()
            || cast.saves.len() != cast.targets.len()
            || (matches!(step.scope, Scope::One) && cast.targets.len() != 1)
            || !faces.is_empty()
        {
            return Err(InvalidRequest);
        }
        let mut pending: BTreeSet<_> = cast.targets.iter().collect();
        if pending.len() != cast.targets.len() {
            return Err(InvalidRequest);
        }
        let total = cast.faces.iter().sum::<u32>();
        let mut components = BTreeMap::new();
        let mut amounts = BTreeMap::new();
        for outcome in cast.saves {
            if !valid(&outcome.target) || !pending.remove(&outcome.target) {
                return Err(InvalidRequest);
            }
            let saved = |total: u32| {
                if outcome.success {
                    match step.success {
                        Success::None => 0,
                        Success::Floor { divisor } => total / divisor,
                    }
                } else {
                    total
                }
            };
            let amount = if let Some(m) = &step.mixed {
                let parts: BTreeMap<_, _> = m
                    .types
                    .iter()
                    .cloned()
                    .zip(totals.iter().copied().map(saved))
                    .collect();
                let sum = parts.values().sum();
                components.insert(outcome.target.clone(), parts);
                sum
            } else {
                saved(total)
            };
            amounts.insert(outcome.target, amount);
        }
        ledger.insert(cast.id.clone());
        Ok(Proposal {
            cast: cast.id,
            artifact: self.digest.clone(),
            ability: step.ability.clone(),
            damage_type: step.damage_type.clone(),
            total,
            amounts,
            components,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn failed_save_batch_is_atomic_and_retry_is_refused() {
        let program = Program {
            action: "a".into(),
            ruleset: "r".into(),
            digest: "d".into(),
            step: Step {
                delayed: None,
                on_failure: None,
                pools: None,
                mixed: None,
                consequences: vec![],
                direct: None,
                selection: None,
                on_death: None,
                ability: "x".into(),
                damage_type: "y".into(),
                base: 2,
                sides: 12,
                growth: Growth::Slot {
                    base: 1,
                    increment: 1,
                },
                scope: Scope::Simultaneous,
                success: Success::Floor { divisor: 2 },
            },
        };
        let mut ledger = BTreeSet::new();
        let request = |second: &str| {
            serde_json::from_value(json!({"action":"a","ruleset":"r","id":"c","level":{"slot":1},"faces":[6,7],"targets":["t","u"],"saves":[{"target":"u","success":true},{"target":second,"success":false}]})).unwrap()
        };
        assert!(program.resolve(request("u"), &mut ledger).is_err());
        assert!(ledger.is_empty());
        let result = program.resolve(request("t"), &mut ledger).unwrap();
        assert_eq!((result.amounts["t"], result.amounts["u"]), (13, 6));
        assert!(program.resolve(request("t"), &mut ledger).is_err());
        assert_eq!(ledger.len(), 1);
    }
}
pub mod allocation;

/// The factory has already admitted the complete enclosing catalog.
pub(crate) fn pool(
    step: &serde_json::Value,
    level: &serde_json::Value,
) -> Result<(u32, u32), EvaluationError> {
    let rule: Step = serde_json::from_value(step.clone()).map_err(|_| InvalidArtifact)?;
    Ok((
        rule.dice(&serde_json::from_value(level.clone()).map_err(|_| InvalidRequest)?)?,
        rule.sides,
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Direct {
    visible: bool,
    blocked: Vec<String>,
    save_bonus: BTreeMap<String, i32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Observation {
    visible: bool,
    cover: String,
}

fn contribution(
    policy: Option<&Direct>,
    observed: Option<&Observation>,
) -> Result<i32, EvaluationError> {
    match (policy, observed) {
        (None, None) => Ok(0),
        (Some(rule), Some(fact))
            if (!rule.visible || fact.visible) && !rule.blocked.contains(&fact.cover) =>
        {
            rule.save_bonus
                .get(&fact.cover)
                .copied()
                .ok_or(InvalidRequest)
        }
        _ => Err(InvalidRequest),
    }
}

impl Program {
    pub(crate) fn action(&self) -> &str {
        &self.action
    }
    pub(crate) fn delayed(&self) -> Option<&serde_json::Value> {
        self.step.delayed.as_ref()
    }
    pub(crate) fn failed_roll(&self) -> Option<&serde_json::Value> {
        self.step.on_failure.as_ref()
    }
    pub(crate) fn selected(&self) -> bool {
        self.step.selection.is_some()
    }
    pub(crate) fn initial_bonus(
        &self,
        observed: Option<&Observation>,
        first: bool,
    ) -> Result<i32, EvaluationError> {
        if first
            && self
                .step
                .selection
                .as_ref()
                .is_some_and(|s| s.first_visible_required)
            && !observed.is_some_and(|o| o.visible)
        {
            return Err(InvalidRequest);
        }
        contribution(self.step.direct.as_ref(), observed)
    }
}

#[cfg(test)]
mod direct_tests {
    use super::*;
    #[test]
    fn direct_save_needs_sight_and_a_permitted_degree() {
        let mut rule = Direct {
            visible: true,
            blocked: vec!["total".into()],
            save_bonus: BTreeMap::from([
                ("half".into(), 2),
                ("three_quarters".into(), 5),
                ("none".into(), 0),
            ]),
        };
        assert!(contribution(Some(&rule), None).is_err());
        for (degree, bonus) in [("half", 2), ("three_quarters", 5), ("none", 0)] {
            let mut obs = Observation {
                visible: true,
                cover: degree.into(),
            };
            assert!(contribution(None, Some(&obs)).is_err());
            assert_eq!(contribution(Some(&rule), Some(&obs)).unwrap(), bonus);
            rule.save_bonus.insert(degree.into(), 0);
            assert_eq!(contribution(Some(&rule), Some(&obs)).unwrap(), 0);
            obs.visible = false;
            assert!(contribution(Some(&rule), Some(&obs)).is_err());
        }
        for degree in ["total", "unknown"] {
            assert!(contribution(
                Some(&rule),
                Some(&Observation {
                    visible: true,
                    cover: degree.into()
                })
            )
            .is_err());
        }
    }
}
