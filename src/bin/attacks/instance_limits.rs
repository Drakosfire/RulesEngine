//! Read-only capacity at one instant, independent of eligibility and grants.
use super::progression::Progression;
use rulesengine::lifecycle::subscriptions::life::applicability::recipients::Requirements;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const PIN: &str = "8b154e1eb0b75fbd43270595b15eb5745d8db1df18bc1798b3a70f45df04c42a";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Increase {
    source: String,
    track: String,
    branch: String,
    anchor: String,
    rank: usize,
    total: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Inputs {
    progression: String,
    recipients: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Limits {
    op: String,
    source: String,
    domain: String,
    total: usize,
    per_definition: usize,
    overrides: Vec<Increase>,
    bindings: BTreeMap<String, String>,
    inputs: Inputs,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Instance {
    instance: String,
    source: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    actor: String,
    instance: String,
    source: String,
    active: Vec<Instance>,
    complete: bool,
    ranks: Vec<(String, usize)>,
    total: usize,
    branches: Vec<(String, String)>,
    facts: Vec<Value>,
}

fn valid(id: &str) -> bool {
    !id.is_empty() && id.trim() == id && id.len() <= 256
}

impl Limits {
    pub(super) fn admit(raw: &str, ranks: &str, recipients: &str) -> Option<Self> {
        if format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN {
            return None;
        }
        let mut program: Value = serde_json::from_str(raw).ok()?;
        if program["schema"] != "h4.action/1"
            || program["held"] != json!([])
            || program["ports"].as_object()?.len() != 1
        {
            return None;
        }
        let l: Self = serde_json::from_value(program["ports"]["instance_limits"].take()).ok()?;
        (l.op == "instance_limits"
            && l.per_definition > 0
            && l.per_definition <= l.total
            && l.inputs.progression == ranks
            && l.inputs.recipients == recipients
            && !l.bindings.is_empty()
            && l.overrides.len() <= 1
            && l.overrides.iter().all(|v| v.total > l.total && v.rank > 0))
        .then_some(l)
    }

    fn capacity(&self, q: &Observation, earned: &Value) -> Option<Value> {
        let mut ids = BTreeSet::new();
        let mut counts = BTreeMap::new();
        let mut present = false;
        for item in &q.active {
            if !valid(&item.instance)
                || !ids.insert(&item.instance)
                || !self.bindings.contains_key(&item.source)
            {
                return None;
            }
            *counts.entry(&item.source).or_insert(0usize) += 1;
            if item.instance == q.instance {
                if item.source != q.source {
                    return None;
                }
                present = true;
            }
        }
        if !valid(&q.instance) {
            return None;
        }
        if !self.bindings.contains_key(&q.source) {
            return Some(json!({"decision":"unspecified"}));
        }
        let mut limit = Some(self.total);
        let mut via = None;
        for change in &self.overrides {
            if !q
                .ranks
                .iter()
                .any(|(track, n)| track == &change.track && *n >= change.rank)
            {
                continue;
            }
            let choice = earned.get(&change.track)?;
            if choice["pending"].as_bool()? {
                limit = None;
            } else if choice["selected"].as_str()? == change.branch {
                if !choice["occurrences"].as_array()?.iter().any(|row| {
                    row["anchor"] == change.anchor
                        && row["owner"] == change.branch
                        && row["rank"] == change.rank
                }) {
                    return None;
                }
                limit = Some(change.total);
                via = Some(&change.source);
            }
        }
        let occupied = ids.len();
        let copies = counts.get(&q.source).copied().unwrap_or_default();
        // A conflict elsewhere cannot establish free capacity. Preserve positive
        // identity for mandatory exits, and any independently proven limit.
        let conflict = counts.values().any(|&n| n > self.per_definition);
        let decision = if present {
            "already_active"
        } else if copies >= self.per_definition {
            "copy_limit"
        } else if occupied
            >= limit.unwrap_or(self.overrides.first().map_or(self.total, |v| v.total))
        {
            "total_limit"
        } else if !q.complete || limit.is_none() || conflict {
            "unknown"
        } else {
            "available"
        };
        Some(
            json!({"decision":decision,"rule":self.source,"domain":self.domain,"via":via,
            "total":limit,"per_definition":self.per_definition,"occupied":occupied,"copies":copies,"complete":q.complete}),
        )
    }

    pub(super) fn evaluate(
        &self,
        raw: Value,
        progression: &Progression,
        recipients: &Requirements,
    ) -> Option<Value> {
        raw.as_object()?;
        if !raw.get("active")?.as_array()?.iter().all(Value::is_object) {
            return None;
        }
        let q: Observation = serde_json::from_value(raw).ok()?;
        let earned =
            progression.lookup(json!({"ranks":q.ranks,"total":q.total,"branches":q.branches}))?;
        let recipient =
            recipients.evaluate(json!({"actor":q.actor,"source":q.source,"facts":q.facts}))?;
        match self.bindings.get(&q.source) {
            Some(evidence)
                if recipient["evidence"].as_str()? == evidence
                    && recipient["decision"] != "unspecified" =>
            {
                ()
            }
            None if recipient["decision"] == "unspecified" => (),
            _ => return None,
        }
        let capacity = self.capacity(&q, &earned)?;
        Some(json!({"instance":q.instance,"recipient":recipient,"capacity":capacity}))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Limits, Observation, Value) {
        let limits:Limits=serde_json::from_value(json!({"op":"instance_limits","source":"fleet","domain":"berths","total":2,"per_definition":2,
          "overrides":[{"track":"navigator","branch":"guild","anchor":"chart","source":"charter","rank":4,"total":5}],
          "bindings":{"boat":"a","sloop":"b"},"inputs":{"progression":"p","recipients":"r"}})).unwrap();
        let q:Observation=serde_json::from_value(json!({"actor":"captain","instance":"new","source":"boat","active":[{"instance":"old","source":"boat"},{"instance":"two","source":"sloop"}],"complete":true,"ranks":[["navigator",4]],"total":4,"branches":[["navigator","guild"]],"facts":[]})).unwrap();
        let earned = json!({"navigator":{"pending":false,"selected":"guild","occurrences":[{"anchor":"chart","owner":"guild","rank":4}]}});
        (limits, q, earned)
    }
    #[test]
    fn independent_limits_and_instances() {
        let (model, mut q, earned) = fixture();
        let r = model.capacity(&q, &earned).unwrap();
        assert_eq!(r["via"], "charter");
        assert_eq!(r["total"], 5);
        assert_eq!(r["decision"], "available");
        q.active[1].source = "boat".into();
        assert_eq!(
            model.capacity(&q, &earned).unwrap()["decision"],
            "copy_limit"
        );
        q.instance = "old".into();
        assert_eq!(
            model.capacity(&q, &earned).unwrap()["decision"],
            "already_active"
        );
        q.active[0].source = "sloop".into();
        assert!(model.capacity(&q, &earned).is_none());
        q.instance = "new".into();
        q.active[1].instance = "old".into();
        assert!(model.capacity(&q, &earned).is_none());
    }
    #[test]
    fn existing_conflicts_hold_only_new_admissions() {
        let (model, mut q, earned) = fixture();
        let decision = |q: &Observation| model.capacity(q, &earned).unwrap()["decision"].clone();
        q.active[0].source = "sloop".into();
        assert_eq!(decision(&q), "available"); // two sloops allowed
        q.active.push(Instance {
            source: "sloop".into(),
            instance: "third".into(),
        });
        assert_eq!(decision(&q), "unknown");
        q.active.reverse();
        assert_eq!(decision(&q), "unknown");
        q.source = "sloop".into();
        assert_eq!(decision(&q), "copy_limit");
        q.instance = "old".into();
        assert_eq!(decision(&q), "already_active");
        q.instance = "new".into();
        q.source = "boat".into();
        q.ranks[0].1 = 3;
        assert_eq!(decision(&q), "total_limit");
    }

    #[test]
    fn incomplete_occupancy_and_unearned_exceptions() {
        let (model, mut q, mut earned) = fixture();
        q.complete = false;
        assert_eq!(model.capacity(&q, &earned).unwrap()["decision"], "unknown");
        q.complete = true;
        earned["navigator"]["occurrences"] = json!([]);
        assert!(model.capacity(&q, &earned).is_none());
        earned["navigator"]["pending"] = json!(true);
        assert_eq!(model.capacity(&q, &earned).unwrap()["decision"], "unknown");
        q.ranks[0].1 = 3;
        assert_eq!(
            model.capacity(&q, &earned).unwrap()["decision"],
            "total_limit"
        );
    }
}
