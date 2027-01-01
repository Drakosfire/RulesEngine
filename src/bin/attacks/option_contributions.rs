//! Resolve contributions from witnessed selections without changing the base track.
//! A check entry is a named contribution, never a combined score or a roll.
use super::{
    alternatives, json, selection, BTreeMap, Deserialize, Digest, Progression, Sha256, Value,
};

const PIN: &str = "f742f39c5687650431546f82ff5da01be95a08885b80649a47a4b698c22b500b";
type Row = BTreeMap<String, Option<String>>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Terms {
    progression: String,
    alternatives: String,
    skills: String,
    effects: BTreeMap<String, Effect>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Effect {
    track: String,
    group: String,
    allowance: Option<Allowance>,
    check: Option<Check>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Allowance {
    column: String,
    amount: u32,
}

impl Allowance {
    fn add(&self, row: &mut Row) -> Option<u32> {
        let slot = row.get_mut(&self.column)?.as_mut()?;
        let count = slot.parse::<u32>().ok()?.checked_add(self.amount)?;
        *slot = count.to_string();
        Some(count)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    axis: String,
    modifier: String,
    minimum: i32,
    skills: Vec<String>,
}

impl Check {
    fn contribution(&self, scores: &BTreeMap<String, usize>, scale: &[i32]) -> Option<Value> {
        let bonus = match scores.get(&self.modifier) {
            Some(n) => Some((*scale.get(n.checked_sub(1)?)?).max(self.minimum)),
            None => None,
        };
        Some(
            json!({"axis":self.axis,"modifier":self.modifier,"skills":self.skills,
            "minimum":self.minimum,"bonus":bonus}),
        )
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observed {
    branches: Vec<(String, String)>,
    picks: Vec<(String, Vec<String>)>,
    scores: BTreeMap<String, usize>,
    roster: Option<selection::Roster>,
    retained_change: Option<selection::Proposal>,
}

impl Progression {
    pub fn attach_contributions(
        &mut self,
        raw: &str,
        rank_digest: &str,
        skill_digest: &str,
    ) -> Option<()> {
        if self.contributions.is_some() || format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN {
            return None;
        }
        let mut p: Value = serde_json::from_str(raw).ok()?;
        if p["schema"] != "h4.action/1"
            || p["held"] != json!([])
            || p["ports"].as_object()?.len() != 1
        {
            return None;
        }
        let terms: Terms =
            serde_json::from_value(p["ports"]["option_contributions"].take()).ok()?;
        if terms.progression != rank_digest
            || terms.alternatives != alternatives::PIN
            || terms.skills != skill_digest
            || terms.effects.is_empty()
        {
            return None;
        }
        let axes = &self.training.as_ref()?.axes;
        self.growth.as_ref()?;
        for (key, e) in &terms.effects {
            if !self
                .alternatives
                .as_ref()?
                .get(&e.group)?
                .contains(&e.track, key)
                || (e.allowance.is_none() && e.check.is_none())
            {
                return None;
            }
            if let Some(a) = &e.allowance {
                self.selection.as_ref()?;
                if a.amount == 0
                    || self
                        .tracks
                        .get(&e.track)?
                        .rows
                        .iter()
                        .any(|row| a.add(&mut row.clone()).is_none())
                {
                    return None;
                }
            }
            if let Some(c) = &e.check {
                if !axes.contains(&c.axis)
                    || !axes.contains(&c.modifier)
                    || c.skills.is_empty()
                    || c.skills.windows(2).any(|pair| pair[0] >= pair[1])
                {
                    return None;
                }
            }
        }
        self.contributions = Some(terms);
        Some(())
    }

    pub(super) fn contributions(
        &self,
        ranks: &[(String, usize)],
        local: &BTreeMap<String, &Row>,
        obs: Observed,
    ) -> Option<Value> {
        let terms = self.contributions.as_ref()?;
        if let Some(proposal) = obs.retained_change {
            // Only the retained, owner-local allowance picks belong here.
            // A change of grant, branch or owner is a different observation.
            if !proposal.has_prior()
                || obs.roster.is_some()
                || !obs.scores.is_empty()
                || !obs.branches.is_empty()
                || obs.picks.is_empty()
            {
                return None;
            }
            let snapshot = alternatives::Inquiry::Snapshot {
                branches: vec![],
                picks: obs.picks.clone(),
            };
            return self.selection.as_ref()?.revise_with(
                &proposal,
                true,
                ranks,
                &self.tracks,
                self.pools.as_ref()?,
                |owner, rank, base| {
                    self.alternatives(&[(owner.to_owned(), rank)], &snapshot)?;
                    let mut row = base.clone();
                    for (group, selected) in &obs.picks {
                        for id in selected {
                            let term = terms.effects.get(id)?;
                            if term.track != owner || &term.group != group {
                                return None;
                            }
                            term.allowance.as_ref()?.add(&mut row)?;
                        }
                    }
                    Some(std::borrow::Cow::Owned(row))
                },
            );
        }
        let scale = &self.growth.as_ref()?.modifiers;
        let axes = &self.training.as_ref()?.axes;
        if obs
            .scores
            .iter()
            .any(|(key, n)| !axes.contains(key) || *n == 0 || *n > scale.len())
        {
            return None;
        }
        let answers = self.alternatives(
            ranks,
            &alternatives::Inquiry::Snapshot {
                branches: obs.branches,
                picks: obs.picks,
            },
        )?;
        let mut adjustments: BTreeMap<String, Row> = BTreeMap::new();
        let mut effects = BTreeMap::new();
        let mut limits = BTreeMap::new();
        for (key, e) in &terms.effects {
            let Some(chosen) = answers.get(&e.group).and_then(|g| g["selected"].as_array()) else {
                continue;
            };
            if !chosen.iter().any(|id| id.as_str() == Some(key.as_str())) {
                continue;
            }
            let mut result = json!({"track":e.track,"group":e.group});
            if let Some(a) = &e.allowance {
                let base = *local.get(&e.track)?;
                let row = adjustments
                    .entry(e.track.clone())
                    .or_insert_with(|| base.clone());
                limits.insert(&e.track, a.add(row)?);
                result["amount"] = json!(a.amount);
            }
            if let Some(c) = &e.check {
                result["check"] = c.contribution(&obs.scores, scale)?;
            }
            effects.insert(key, result);
        }
        if let Some(roster) = obs.roster {
            let mut active = local.clone();
            for (owner, row) in &adjustments {
                active.insert(owner.clone(), row);
            }
            return self
                .selection
                .as_ref()?
                .roster(&roster, self.pools.as_ref()?, &active);
        }
        Some(json!({"effects":effects,"limits":limits}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn never_mutate_base_or_wrap_a_counter() {
        let a = Allowance {
            column: "Charts".into(),
            amount: 2,
        };
        let base = Row::from([("Charts".into(), Some("3".into()))]);
        let mut active = base.clone();
        assert_eq!(a.add(&mut active), Some(5));
        assert_eq!(base["Charts"].as_deref(), Some("3"));
        assert!(a.add(&mut Row::new()).is_none());
        active.insert("Charts".into(), Some(u32::MAX.to_string()));
        assert!(a.add(&mut active).is_none());
    }
    #[test]
    fn missing_modifier_is_distinct_from_a_low_score() {
        let c = Check {
            axis: "focus".into(),
            modifier: "nerve".into(),
            minimum: 2,
            skills: vec!["pilot".into()],
        };
        for (n, expected) in [
            (None, Value::Null),
            (Some(1), json!(2)),
            (Some(2), json!(5)),
        ] {
            let values = n
                .map(|v| BTreeMap::from([("nerve".to_string(), v)]))
                .unwrap_or_default();
            let result = c.contribution(&values, &[-4, 5]).unwrap();
            assert_eq!(result["bonus"], expected);
            assert_eq!(result["axis"], "focus");
        }
    }
}
