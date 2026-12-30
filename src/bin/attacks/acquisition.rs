//! An observed order explains when a local rank was earned. A comparison
//! never activates grants or supplies a missing score from a later step.
use super::{json, BTreeMap, Deserialize, Progression, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Path {
    order: Vec<String>,
    observations: Vec<(usize, BTreeMap<String, i32>)>,
}

impl Progression {
    pub(super) fn acquisition(
        &self,
        ranks: &[(String, usize)],
        total: usize,
        path: &Path,
    ) -> Option<Value> {
        let entry = self.entry.as_ref()?;
        if path.order.len() != total || path.observations.len() >= ranks.len() {
            return None;
        }
        let mut facts = BTreeMap::new();
        for (at, fields) in &path.observations {
            if fields.is_empty() || facts.insert(*at, fields).is_some() {
                return None;
            }
        }
        let mut held = BTreeMap::new();
        let mut steps = Vec::new();
        let mut entries = Vec::new();
        let empty = BTreeMap::new();
        for (index, owner) in path.order.iter().enumerate() {
            let level = index + 1;
            let row = self.levels.get(index)?;
            if !self.tracks.contains_key(owner) {
                return None;
            }
            if index > 0 && !held.contains_key(owner) {
                let scores = facts.remove(&level).unwrap_or(&empty);
                let relevant = || held.keys().chain(std::iter::once(owner));
                for (field, value) in scores {
                    if !relevant().any(|t| entry.clauses[t].fields.contains(field))
                        || self
                            .growth
                            .as_ref()
                            .is_some_and(|g| *value < 1 || *value as usize > g.modifiers.len())
                    {
                        return None;
                    }
                }
                let mut answer = entry.evaluate(&held, scores, false);
                let met = answer["candidates"].get(owner)?.clone();
                answer["checks"]
                    .as_object_mut()?
                    .retain(|k, _| k == owner || held.contains_key(k));
                entries.push(json!({"level":level, "met":met, "checks":answer["checks"]}));
            }
            let rank = held.entry(owner.clone()).or_insert(0usize);
            *rank += 1;
            steps.push((level, owner, *rank, row.bonus));
        }
        if !facts.is_empty() || ranks.iter().any(|(k, n)| held.get(k) != Some(n)) {
            return None;
        }
        Some(json!({"steps":steps,"entries":entries,"minimum":entry.minimum}))
    }
}
