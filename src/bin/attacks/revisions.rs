//! Check complete proposed sets only. No actor state, grant or permission.
use super::{count, json, BTreeMap, BTreeSet, Deserialize, Pools, Row, Selection, Track, Value};
use serde::Serialize;
use std::borrow::Cow;

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Event {
    Advance,
    Refresh,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum Limit {
    One,
    All,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rule {
    event: Event,
    limit: Limit,
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Moment {
    Initial,
    Advance,
    Refresh,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Set {
    selected: Vec<String>,
    // Positive observations at this boundary, not a complete library.
    collection: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Proposal {
    source: String,
    moment: Moment,
    before: Option<Set>,
    after: Set,
}

impl Proposal {
    pub(in super::super) fn has_prior(&self) -> bool {
        self.before.is_some()
    }
}

fn free_set<'a>(ids: &'a [String], src: &super::Source, row: &Row) -> Option<BTreeSet<&'a str>> {
    let free: BTreeSet<_> = ids.iter().map(String::as_str).collect();
    if free.len() != ids.len()
        || free.len() != src.free_count(row)? as usize
        || free.iter().any(|id| src.options.get(*id) != Some(&0))
    {
        return None;
    }
    Some(free)
}

impl Set {
    fn check(
        &self,
        key: &str,
        src: &super::Source,
        row: &Row,
        pools: &Pools,
        free: bool,
    ) -> Option<BTreeSet<&str>> {
        if free {
            if self.collection.is_some() {
                return None;
            }
            return free_set(&self.selected, src, row);
        }
        let ceiling = pools.local_ceiling(key, row)?;
        let eligible = |id: &str| src.options.get(id).is_some_and(|&t| t > 0 && t <= ceiling);
        let selected: BTreeSet<_> = self.selected.iter().map(String::as_str).collect();
        if selected.len() != self.selected.len()
            || selected.len() != count(row, &src.prepared)? as usize
            || selected.iter().any(|id| !eligible(id))
        {
            return None;
        }
        match (&self.collection, src.requires_collection) {
            (Some(ids), true) => {
                let known: BTreeSet<_> = ids.iter().map(String::as_str).collect();
                if known.len() != ids.len()
                    || !selected.is_subset(&known)
                    || known.iter().any(|id| !eligible(id))
                {
                    return None;
                }
            }
            (None, false) => {}
            _ => return None,
        }
        Some(selected)
    }
}

// A current observation carries no claim about the previous set or how it changed.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in super::super) struct Roster {
    source: String,
    cantrips: Vec<String>,
    prepared: Set,
}

impl Selection {
    pub(in super::super) fn roster(
        &self,
        snapshot: &Roster,
        pools: &Pools,
        local: &BTreeMap<String, &Row>,
    ) -> Option<Value> {
        let key = &snapshot.source;
        let row = local.get(key)?;
        let src = self.sources.get(key)?;
        let free = free_set(&snapshot.cantrips, src, row)?;
        let selected = snapshot.prepared.check(key, src, row, pools, false)?;
        let describe = |ids: BTreeSet<&str>| {
            ids.into_iter()
                .map(|id| {
                    let label = self.labels.get(id)?;
                    let tier = src.options.get(id)?;
                    Some(json!({"id":id,"label":label,"tier":tier}))
                })
                .collect::<Option<Vec<_>>>()
        };
        Some(json!({"source":key, "cantrips":describe(free)?, "prepared":describe(selected)?}))
    }
}

impl Selection {
    fn policies(&self, free: bool) -> Option<&BTreeMap<String, Rule>> {
        if free {
            self.free_changes.as_ref()
        } else {
            self.changes.as_ref()
        }
    }

    pub(in super::super) fn windows(
        &self,
        local: &BTreeMap<String, &Row>,
        free: bool,
    ) -> Option<Value> {
        let changes = self.policies(free)?;
        let rules: BTreeMap<_, _> = changes
            .iter()
            .filter(|(key, _)| local.contains_key(*key))
            .collect();
        Some(json!(rules))
    }

    // The request identifies the resulting rank. Advance means one local
    // step, even if another track would have offered more capacity.
    pub(in super::super) fn revise(
        &self,
        proposal: &Proposal,
        free: bool,
        ranks: &[(String, usize)],
        tracks: &BTreeMap<String, Track>,
        pools: &Pools,
    ) -> Option<Value> {
        self.revise_with(proposal, free, ranks, tracks, pools, |_, _, row| {
            Some(Cow::Borrowed(row))
        })
    }

    // A retained allowance changes the observed capacities, never the event,
    // list membership, or the number of permitted replacements.
    pub(in super::super) fn revise_with<'a>(
        &self,
        proposal: &Proposal,
        free: bool,
        ranks: &[(String, usize)],
        tracks: &'a BTreeMap<String, Track>,
        pools: &Pools,
        qualify: impl Fn(&str, usize, &'a Row) -> Option<Cow<'a, Row>>,
    ) -> Option<Value> {
        let key = &proposal.source;
        let policy = self.policies(free)?.get(key)?;
        let src = self.sources.get(key)?;
        let rank = ranks.iter().find(|(id, _)| id == key)?.1;
        let rows = &tracks.get(key)?.rows;
        let at = rank.checked_sub(1)?;
        let current = qualify(key, rank, rows.get(at)?)?;
        let after = proposal.after.check(key, src, &current, pools, free)?;
        let (before, event) = match (&proposal.moment, &proposal.before) {
            (Moment::Initial, None) if at == 0 => (BTreeSet::new(), None),
            (Moment::Advance, Some(old)) => (
                old.check(
                    key,
                    src,
                    qualify(key, at, rows.get(at.checked_sub(1)?)?)?.as_ref(),
                    pools,
                    free,
                )?,
                Some(Event::Advance),
            ),
            (Moment::Refresh, Some(old)) => (
                old.check(key, src, &current, pools, free)?,
                Some(Event::Refresh),
            ),
            _ => return None,
        };
        let allowance = if event != Some(policy.event) {
            0
        } else {
            match policy.limit {
                Limit::All => before.len(),
                Limit::One => 1,
            }
        };
        let removed = before.difference(&after).count();
        let growth = after.len().checked_sub(before.len())?;
        Some(
            json!({"within_limit":removed<=allowance,"removed":removed,"growth":growth,"allowance":allowance}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_extra_course_is_not_an_extra_exchange() {
        let mut selection: Selection = serde_json::from_value(json!({
            "sources":{"crew":{"prepared":"jobs","cantrips":"courses",
                "requires_collection":false,"options":{"a":0,"b":0,"c":0,"d":0,"e":0},"holds":{}}},
            "labels":{}
        }))
        .unwrap();
        selection
            .attach(json!({"crew":{"event":"advance","limit":"one"}}))
            .unwrap();
        let tracks = serde_json::from_value(json!({"crew":{"table":"Learn",
            "rows":[{"courses":"1"},{"courses":"2"}]}}))
        .unwrap();
        let pools = serde_json::from_value(json!({"minimum":2,"rounding":"ceil_agreement",
            "sources":{},"independent":{},"schedule":[]}))
        .unwrap();
        let ranks = [("crew".to_string(), 2)];
        let proposal = serde_json::from_value(json!({"source":"crew","moment":"advance",
            "before":{"selected":["a","b"]},"after":{"selected":["c","d","e"]}}))
        .unwrap();
        let check = |earliest| {
            selection.revise_with(
                &proposal,
                true,
                &ranks,
                &tracks,
                &pools,
                |source, rank, row| {
                    assert_eq!(source, "crew");
                    if rank < earliest {
                        return None;
                    }
                    let mut active = row.clone();
                    active.insert("courses".into(), Some((rank + 1).to_string()));
                    Some(Cow::Owned(active))
                },
            )
        };
        assert_eq!(
            check(1),
            Some(json!({"growth":1,"removed":2,"allowance":1,"within_limit":false}))
        );
        assert_eq!(check(2), None);
        assert_eq!(
            selection.revise(&proposal, true, &ranks, &tracks, &pools),
            None
        );
    }
}
