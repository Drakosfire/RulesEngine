//! Positive item grants only. Neither row order nor missing evidence determines eligibility.
use super::{
    alternatives, json, BTreeMap, BTreeSet, Deserialize, Digest, Progression, Sha256, Value,
};

pub(super) const PIN: &str = "9254d935f41fee0ed034ea889beb890f6df10cb8dbcf4223a483332875587877";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observation {
    first: Option<String>,
    branches: Vec<(String, String)>,
    picks: Vec<(String, Vec<String>)>,
}

#[derive(Deserialize, Clone, Copy, Ord, PartialOrd, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Phase {
    Initial,
    Joining,
    Choice,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    track: String,
    phase: Phase,
    group: Option<String>,
    items: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Terms {
    progression: String,
    alternatives: String,
    items: BTreeMap<String, Value>,
    scopes: BTreeMap<String, Scope>,
}

impl Progression {
    pub fn attach_equipment_training(&mut self, raw: &str, rank_digest: &str) -> Option<()> {
        if self.equipment_training.is_some()
            || format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN
        {
            return None;
        }
        let mut p: Value = serde_json::from_str(raw).ok()?;
        if p["schema"] != "h4.action/1"
            || p["held"] != json!([])
            || p["ports"].as_object()?.len() != 1
        {
            return None;
        }
        let terms: Terms = serde_json::from_value(p["ports"]["equipment_training"].take()).ok()?;
        let groups = self.alternatives.as_ref()?;
        if terms.progression != rank_digest
            || terms.alternatives != alternatives::PIN
            || terms.items.is_empty()
        {
            return None;
        }
        let mut roles = BTreeSet::new();
        for (key, scope) in &terms.scopes {
            if key.trim().is_empty()
                || !self.tracks.contains_key(&scope.track)
                || scope.items.windows(2).any(|w| w[0] >= w[1])
                || scope
                    .items
                    .iter()
                    .any(|i| i.is_empty() || !terms.items.contains_key(i))
            {
                return None;
            }
            match scope.phase {
                Phase::Choice => {
                    if !groups
                        .get(scope.group.as_ref()?)?
                        .contains(&scope.track, key)
                    {
                        return None;
                    }
                }
                phase => {
                    if scope.group.is_some() || !roles.insert((&scope.track, phase)) {
                        return None;
                    }
                }
            }
        }
        if roles.len() != 2 * self.tracks.len() {
            return None;
        }
        self.equipment_training = Some(terms);
        Some(())
    }

    pub(super) fn equipment_training(
        &self,
        ranks: &[(String, usize)],
        input: Observation,
    ) -> Option<Value> {
        let terms = self.equipment_training.as_ref()?;
        let decisions = self.alternatives(
            ranks,
            &alternatives::Inquiry::Snapshot {
                branches: input.branches,
                picks: input.picks,
            },
        )?;
        terms.resolve(ranks, input.first.as_deref(), &decisions)
    }
}

impl Terms {
    pub(super) fn contains(&self, item: &str) -> bool {
        self.items.contains_key(item)
    }
    fn resolve(
        &self,
        ranks: &[(String, usize)],
        first: Option<&str>,
        decisions: &Value,
    ) -> Option<Value> {
        let first = match (first, ranks) {
            (None, [(only, _)]) => Some(only.as_str()),
            (Some(key), _) if !ranks.iter().any(|(k, _)| k == key) => return None,
            _ => first,
        };
        let mut pending = BTreeSet::new();
        let mut active = BTreeSet::new();
        let mut contributors: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (key, scope) in &self.scopes {
            if !ranks.iter().any(|(k, _)| k == &scope.track) {
                continue;
            }
            let applies = match scope.phase {
                Phase::Initial => first == Some(scope.track.as_str()),
                Phase::Joining => first.is_some_and(|k| k != scope.track),
                Phase::Choice => {
                    let group = scope.group.as_ref()?;
                    let Some(row) = decisions.get(group) else {
                        continue;
                    };
                    let values = row.get("selected")?;
                    if values.is_null() {
                        pending.insert(group);
                        continue;
                    }
                    values.as_array()?.iter().any(|v| v == key)
                }
            };
            if applies {
                active.insert(key);
                for item in &scope.items {
                    contributors.entry(item).or_default().push(key);
                }
            }
        }
        Some(json!({"first":first,"pending":pending,"active":active,"contributors":contributors}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_implicit_order_or_stacking() {
        let t: Terms = serde_json::from_value(json!({"progression":"p","alternatives":"a",
        "items":{"radio":{},"lens":{}},
        "scopes":{
            "academy":{"track":"pilot","phase":"initial","items":["radio"]},
            "field":{"track":"crew","phase":"joining","items":["radio"]},
            "survey":{"track":"crew","phase":"choice","group":"post","items":["lens","radio"]}
        }}))
        .unwrap();
        let ranks = [("crew".into(), 2), ("pilot".into(), 1)];
        let decisions = json!({"post":{"selected":["survey"]}});
        assert!(t.resolve(&ranks, Some("visitor"), &decisions).is_none());
        let unknown = t.resolve(&ranks, None, &decisions).unwrap();
        assert_eq!(unknown["active"], json!(["survey"]));
        let known = t.resolve(&ranks, Some("pilot"), &decisions).unwrap();
        assert_eq!(
            known["contributors"]["radio"],
            json!(["academy", "field", "survey"])
        );
        let unset = t
            .resolve(&ranks, Some("pilot"), &json!({"post":{"selected":null}}))
            .unwrap();
        assert_eq!(unset["pending"], json!(["post"]));
        assert_eq!(unset["contributors"], json!({"radio":["academy","field"]}));
    }
}
