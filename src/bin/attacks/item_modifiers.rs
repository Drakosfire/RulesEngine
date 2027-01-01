//! Read-only composition from installed item terms. A candidate needs an
//! independent active-copy witness. The caller supplies observations, never
//! properties to grant, eligible outcomes, or adjustments.
use super::{instance_limits::Limits, progression::Progression};
use rulesengine::lifecycle::subscriptions::life::{
    applicability::recipients::Requirements, composition::items::Factory,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

type Map<T> = BTreeMap<String, T>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Copy {
    instance: String,
    source: String,
    observed: Map<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Basis {
    value: i64,
    // Explicitly empty for a known unadjusted basis. Omit the whole
    // property when the host cannot establish what is in a total.
    included: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    actor: String,
    complete: bool,
    ranks: Vec<(String, usize)>,
    total: usize,
    branches: Vec<(String, String)>,
    active: Vec<Copy>,
    basis: Map<Basis>,
}

fn valid(k: &str) -> bool {
    !k.is_empty() && k.trim() == k && k.len() <= 256
}

#[derive(Default)]
struct Projection {
    decisions: Map<Value>,
    amounts: Map<Map<i64>>,
    unknown: BTreeSet<String>,
}
impl Projection {
    fn observe(&mut self, item: &Copy, terms: &Value, proof: &str) -> Option<()> {
        let required = terms.get("requirements")?.as_object()?;
        let changes = terms.get("add")?.as_object()?;
        if !item.observed.keys().all(|k| required.contains_key(k)) {
            return None;
        }
        let mut missing = BTreeSet::new();
        let mut inactive = false;
        for (name, expected) in required {
            match item.observed.get(name) {
                None => {
                    missing.insert(name);
                }
                Some(actual) => inactive |= *actual != expected.as_bool()?,
            }
        }
        let state = if inactive {
            missing.clear();
            "inactive"
        } else if !missing.is_empty() {
            self.unknown.extend(changes.keys().cloned());
            "unknown"
        } else {
            for (key, delta) in changes {
                self.amounts
                    .entry(key.clone())
                    .or_default()
                    .insert(item.instance.clone(), delta.as_i64()?);
            }
            "applies"
        };
        self.decisions.insert(
            item.instance.clone(),
            json!({"decision":state,"source":item.source,"proof":proof,"missing":missing}),
        );
        Some(())
    }

    fn finish(self, q: &Query, hold: Option<&str>) -> Option<Value> {
        let mut properties = Map::new();
        let keys: BTreeSet<_> = self
            .amounts
            .keys()
            .chain(self.unknown.iter())
            .chain(q.basis.keys())
            .collect();
        for k in keys {
            let empty = Map::new();
            let amounts = self.amounts.get(k).unwrap_or(&empty);
            let row = if let Some(reason) = hold {
                json!({"decision":"held","reason":reason})
            } else if self.unknown.contains(k) {
                json!({"decision":"held","reason":"observation"})
            } else if let Some(base) = q.basis.get(k) {
                let included: BTreeSet<_> = base.included.iter().collect();
                if included.len() != base.included.len()
                    || !included.iter().all(|i| amounts.contains_key(*i))
                {
                    json!({"decision":"held","reason":"basis"})
                } else {
                    let mut total = base.value;
                    for (identity, amount) in amounts {
                        if !included.contains(identity) {
                            total = total.checked_add(*amount)?;
                        }
                    }
                    json!({"decision":"resolved","value":total,"base":base.value,"included":included,"sources":amounts})
                }
            } else {
                json!({"decision":"held","reason":"basis"})
            };
            properties.insert(k.clone(), row);
        }
        Some(json!({"actor":q.actor,"hold":hold,"copies":self.decisions,"properties":properties}))
    }
}

pub(super) fn evaluate(
    raw: Value,
    items: &Factory,
    limits: &Limits,
    progression: &Progression,
    recipients: &Requirements,
) -> Option<Value> {
    raw.as_object()?;
    if !raw.get("active")?.as_array()?.iter().all(Value::is_object)
        || !raw
            .get("basis")?
            .as_object()?
            .values()
            .all(Value::is_object)
    {
        return None;
    }
    let mut q: Query = serde_json::from_value(raw).ok()?;
    q.active.sort_by(|a, b| a.instance.cmp(&b.instance));
    if !valid(&q.actor)
        || !q.basis.keys().all(|k| valid(k))
        || q.active
            .windows(2)
            .any(|pair| pair[0].instance == pair[1].instance)
    {
        return None;
    }
    let active: Vec<_> = q
        .active
        .iter()
        .map(|p| json!({"instance":p.instance,"source":p.source}))
        .collect();
    let mut projection = Projection::default();
    let mut counts = Map::<usize>::new();
    // An unknown active source is not evidence of a zero bonus.
    for item in &q.active {
        if !valid(&item.instance) || !valid(&item.source) {
            return None;
        }
        *counts.entry(item.source.clone()).or_default() += 1;
        if items.modifier_terms(&item.source).is_none() {
            projection.decisions.insert(
                item.instance.clone(),
                json!({"decision":"unsupported","source":item.source}),
            );
        }
    }
    if !projection.decisions.is_empty() {
        return projection.finish(&q, Some("unsupported"));
    }
    if !q.complete {
        return projection.finish(&q, Some("incomplete"));
    }
    for item in &q.active {
        let (terms, proof) = items.modifier_terms(&item.source)?;
        let report = limits.evaluate(
            json!({"actor":q.actor,"instance":item.instance,"source":item.source,
            "active":active,"complete":q.complete,"ranks":q.ranks,"total":q.total,
            "branches":q.branches,"facts":[]}),
            progression,
            recipients,
        )?;
        let cap = &report["capacity"];
        if report["recipient"]["decision"] != "unrestricted" || cap["decision"] != "already_active"
        {
            return Projection::default().finish(&q, Some("eligibility"));
        }
        if !cap["total"]
            .as_u64()
            .is_some_and(|n| active.len() as u64 <= n)
            || counts[&item.source] as u64 > cap["per_definition"].as_u64()?
        {
            return Projection::default().finish(&q, Some("capacity"));
        }
        projection.observe(item, terms, proof)?;
    }
    projection.finish(&q, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn trial(condition: Option<bool>, included: Vec<String>, base: i64) -> Option<Value> {
        let copy = Copy {
            instance: "patch".into(),
            source: "sail".into(),
            observed: condition.map_or_else(Map::new, |v| Map::from([("wet".into(), v)])),
        };
        let mut evaluation = Projection::default();
        evaluation.observe(
            &copy,
            &json!({"requirements":{"wet":false},"add":{"speed":-2,"signal":1}}),
            "example",
        )?;
        let q = Query {
            actor: "ship".into(),
            complete: true,
            ranks: vec![],
            total: 1,
            branches: vec![],
            active: vec![copy],
            basis: Map::from([(
                "speed".into(),
                Basis {
                    value: base,
                    included,
                },
            )]),
        };
        evaluation.finish(&q, None)
    }
    #[test]
    fn signed_cost_is_applied_once_and_only_with_a_known_basis() {
        let observed = trial(Some(false), vec![], 10).unwrap();
        assert_eq!(observed["properties"]["speed"]["value"], 8);
        assert_eq!(observed["properties"]["signal"]["reason"], "basis");
        let included = trial(Some(false), vec!["patch".into()], 8).unwrap();
        assert_eq!(included["properties"]["speed"]["value"], 8);
        assert_eq!(included["properties"]["speed"]["sources"]["patch"], -2);
        assert!(trial(Some(false), vec![], i64::MIN).is_none());
    }
    #[test]
    fn unknown_inactive_and_stale_are_distinct() {
        assert_eq!(
            trial(None, vec![], 10).unwrap()["properties"]["speed"]["reason"],
            "observation"
        );
        assert_eq!(
            trial(Some(true), vec![], 10).unwrap()["properties"]["speed"]["value"],
            10
        );
        assert_eq!(
            trial(Some(true), vec!["patch".into()], 8).unwrap()["properties"]["speed"]["reason"],
            "basis"
        );
    }
}
