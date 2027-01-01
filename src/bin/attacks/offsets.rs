//! Read-only source-local offsets. A missing observation affects only
//! its dependents. No choice, payment or action is authorized here.
use super::{json, BTreeMap, Deserialize, Digest, Progression, Sha256, Value};

const PIN: &str = "a3496797be7cdf73d4e707dc1d60b191e79eefd76dfd73570d4f277d10a0ab41";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Terms {
    progression: String,
    inputs: BTreeMap<String, String>,
    bases: BTreeMap<String, i32>,
}

impl Terms {
    pub(super) fn observe(
        &self,
        owners: &[(String, usize)],
        scores: &BTreeMap<String, usize>,
        axes: &[String],
        scale: &[i32],
        bonus: i32,
    ) -> Option<Value> {
        if scores
            .iter()
            .any(|(axis, n)| !axes.contains(axis) || *n == 0 || *n > scale.len())
        {
            return None;
        }
        let mut results = BTreeMap::new();
        for (owner, _) in owners {
            let Some(axis) = self.inputs.get(owner) else {
                continue;
            };
            let values = match scores.get(axis) {
                None => None,
                Some(n) => {
                    let total = scale.get(n.checked_sub(1)?)?.checked_add(bonus)?;
                    let mut row = BTreeMap::new();
                    for (key, base) in &self.bases {
                        row.insert(key, base.checked_add(total)?);
                    }
                    Some(row)
                }
            };
            results.insert(owner, json!({"axis":axis,"values":values}));
        }
        Some(json!(results))
    }
}

impl Progression {
    pub fn attach_offsets(&mut self, raw: &str, rank_digest: &str) -> Option<()> {
        if self.offsets.is_some() || format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN {
            return None;
        }
        let mut body: Value = serde_json::from_str(raw).ok()?;
        if body["schema"] != "h4.action/1"
            || body["held"] != json!([])
            || body["ports"].as_object()?.len() != 1
        {
            return None;
        }
        let terms: Terms = serde_json::from_value(body["ports"]["ranked_offsets"].take()).ok()?;
        let axes = &self.training.as_ref()?.axes;
        if terms.progression != rank_digest
            || terms.bases.is_empty()
            || terms.inputs.is_empty()
            || self.growth.as_ref()?.modifiers.is_empty()
            || terms
                .inputs
                .iter()
                .any(|(k, v)| !self.tracks.contains_key(k) || !axes.contains(v))
        {
            return None;
        }
        self.offsets = Some(terms);
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms() -> Terms {
        serde_json::from_value(json!({
            "progression":"profile","inputs":{"pilot":"focus","scout":"wit","guide":"focus"},
            "bases":{"navigation":-2,"repair":11}
        }))
        .unwrap()
    }

    #[test]
    fn shared_inputs_keep_source_identity() {
        let supplied = BTreeMap::from([("focus".into(), 2)]);
        let answer = terms().observe(
            &[
                ("pilot".into(), 2),
                ("guide".into(), 1),
                ("crew".into(), 1),
                ("scout".into(), 1),
            ],
            &supplied,
            &["focus".into(), "wit".into()],
            &[-3, 2],
            4,
        );
        let equal = json!({"axis":"focus","values":{"navigation":4,"repair":17}});
        assert_eq!(
            answer,
            Some(json!({"guide":equal,"pilot":equal,"scout":{"axis":"wit","values":null}}))
        );
    }

    #[test]
    fn invalid_scores_or_overflow_do_not_return_partial_answers() {
        let q = terms();
        let rows = [("pilot".into(), 1)];
        let test = |key: &str, score, bonus| {
            q.observe(
                &rows,
                &BTreeMap::from([(key.into(), score)]),
                &["focus".into()],
                &[-1, 1],
                bonus,
            )
        };
        for (key, score) in [("focus", 0), ("focus", 3), ("unknown", 1)] {
            assert!(test(key, score, 0).is_none());
        }
        assert!(test("focus", 2, i32::MAX).is_none());
        assert!(test("focus", 1, i32::MAX).is_none());
    }
}
