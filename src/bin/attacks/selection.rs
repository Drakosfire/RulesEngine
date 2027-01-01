//! Source-local choice domains. No acquired choices, balances or execution authority.
use super::{capacity::Pools, json, BTreeMap, BTreeSet, Deserialize, Track, Value};

#[path = "revisions.rs"]
mod revisions;
pub(super) use revisions::{Proposal, Roster};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    prepared: String,
    cantrips: Option<String>,
    requires_collection: bool,
    options: BTreeMap<String, u32>,
    holds: BTreeMap<String, String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Selection {
    #[serde(skip)]
    free_changes: Option<BTreeMap<String, revisions::Rule>>,
    changes: Option<BTreeMap<String, revisions::Rule>>,
    labels: BTreeMap<String, String>,
    sources: BTreeMap<String, Source>,
}

type Row = BTreeMap<String, Option<String>>;
fn count(row: &Row, field: &str) -> Option<u32> {
    row.get(field)?.as_ref()?.parse().ok().filter(|&n| n > 0)
}

/// One source-scoped observation supplied by the host. Selected and
/// collected refer to this exact member in the same revision.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observation {
    source: String,
    option: String,
    selected: bool,
    collected: bool,
    pub(super) scores: BTreeMap<String, usize>,
}

impl Source {
    fn state(&self, tier: u32, ceiling: u32) -> &'static str {
        if tier == 0 {
            "cantrip"
        } else if tier > ceiling {
            "higher"
        } else if self.requires_collection {
            "collection"
        } else {
            "ordinary"
        }
    }

    fn free_count(&self, row: &Row) -> Option<u32> {
        match &self.cantrips {
            Some(f) => count(row, f),
            None => Some(0),
        }
    }
}

impl Selection {
    pub(super) fn label(&self, track: &str, choice: &str) -> Option<&str> {
        self.sources.get(track)?;
        self.labels.get(choice).map(String::as_str)
    }
    pub(super) fn attach(&mut self, rules: Value) -> Option<()> {
        let rules: BTreeMap<String, revisions::Rule> = serde_json::from_value(rules).ok()?;
        let owners = self
            .sources
            .iter()
            .filter(|(_, s)| s.cantrips.is_some())
            .map(|(k, _)| k);
        if self.free_changes.is_some() || rules.is_empty() || !rules.keys().eq(owners) {
            return None;
        }
        self.free_changes = Some(rules);
        Some(())
    }

    pub(super) fn validate(&self, tracks: &BTreeMap<String, Track>, pools: &Pools) -> Option<()> {
        if self
            .changes
            .as_ref()
            .is_some_and(|x| !x.keys().eq(self.sources.keys()))
            || self.sources.is_empty()
            || self.labels.is_empty()
            || self
                .labels
                .iter()
                .any(|(id, v)| id.is_empty() || v.trim().is_empty())
            || self.labels.values().collect::<BTreeSet<_>>().len() != self.labels.len()
            || !pools.covers(self.sources.keys())
        {
            return None;
        }
        let mut seen = BTreeSet::new();
        for (key, s) in &self.sources {
            if s.options.is_empty()
                || Some(&s.prepared) == s.cantrips.as_ref()
                || s.holds.iter().any(|(id, why)| {
                    s.options.contains_key(id)
                        || !matches!(why.as_str(), "conflicting_classification" | "missing_row")
                })
                || s.options.values().any(|&v| v == 0 && s.cantrips.is_none())
            {
                return None;
            }
            for id in s.options.keys().chain(s.holds.keys()) {
                self.labels.get(id)?;
                seen.insert(id);
            }
            for row in &tracks.get(key)?.rows {
                count(row, &s.prepared)?;
                if let Some(f) = &s.cantrips {
                    count(row, f)?;
                }
                pools.local_ceiling(key, row)?;
            }
        }
        (seen.len() == self.labels.len()).then_some(())
    }

    /// This checks one observed member. Balances, activation and
    /// independent grants stay with their owning programs.
    pub(super) fn membership(
        &self,
        pools: &Pools,
        local: &BTreeMap<String, &Row>,
        observation: &Observation,
        values: &Value,
        bonus: i32,
        ranks: &[(String, usize)],
    ) -> Option<Value> {
        let Observation {
            source,
            option,
            selected,
            collected,
            ..
        } = observation;
        let hold = |reason: &str| Some(json!({"status":"hold","reason":reason}));
        let row = local.get(source)?;
        let label = self.labels.get(option)?;
        let Some(track) = self.sources.get(source) else {
            return hold("outside");
        };
        let Some(&tier) = track.options.get(option) else {
            return hold(
                track
                    .holds
                    .get(option)
                    .map(String::as_str)
                    .unwrap_or("outside"),
            );
        };
        let state = track.state(tier, pools.local_ceiling(source, row)?);
        if state == "higher" {
            return hold(state);
        }
        if !selected {
            return hold("selection");
        }
        if state == "collection" && !collected {
            return hold("collection");
        }
        let profile = values.get(source)?;
        if profile.get("values")?.is_null() {
            return hold("score");
        }
        Some(json!({
            "status":"qualified", "source":source, "option":option, "label":label,
            "tier":tier, "basis":state, "profile":profile, "bonus":bonus,
            "pools":pools.lookup(ranks,local)?,
        }))
    }

    pub(super) fn lookup(&self, pools: &Pools, local: &BTreeMap<String, &Row>) -> Option<Value> {
        let mut result = BTreeMap::new();
        for (key, row) in local {
            let Some(s) = self.sources.get(key) else {
                continue;
            };
            let ceiling = pools.local_ceiling(key, row)?;
            let free = s.free_count(row)?;
            let mut options = BTreeMap::new();
            for (id, &tier) in &s.options {
                let status = s.state(tier, ceiling);
                options.insert(id, json!([self.labels.get(id)?, tier, status]));
            }
            for (id, why) in &s.holds {
                options.insert(id, json!([self.labels.get(id)?, null, why]));
            }
            result.insert(
                key,
                json!({
                    "ceiling":ceiling, "prepared":count(row,&s.prepared)?,
                    "cantrips":free, "options":options
                }),
            );
        }
        Some(json!({"sources":result,"otherwise":"outside"}))
    }
}
