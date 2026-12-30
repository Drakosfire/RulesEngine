//! Choices belong to their granting source. Compare only within the same earned schedule.
use super::{
    equipment_training, json, BTreeMap, BTreeSet, Deserialize, Digest, Progression, Sha256, Value,
};

const PIN: &str = "a963ac1b389908828bee0640a618fea9370a08a3dd4556d537cc9019a4b606bd";

type Picks = Vec<(String, Vec<String>)>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observation {
    training: equipment_training::Observation,
    selections: Picks,
    exchange: Option<Exchange>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Exchange {
    event: String,
    after: Picks,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    track: String,
    anchor: String,
    rank: usize,
    limits: Vec<usize>,
    items: Vec<String>,
    requires_training: bool,
    event: String,
    source: String,
    changes: Vec<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Domains {
    progression: String,
    equipment_training: String,
    groups: BTreeMap<String, Definition>,
    options: BTreeMap<String, Value>,
}

impl Progression {
    pub fn attach_ranked_selection(&mut self, raw: &str, rank_digest: &str) -> Option<()> {
        if self.ranked_selection.is_some() || format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN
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
        let terms: Domains = serde_json::from_value(p["ports"]["ranked_selection"].take()).ok()?;
        let training = self.equipment_training.as_ref()?;
        if terms.progression != rank_digest
            || terms.equipment_training != equipment_training::PIN
            || terms.groups.is_empty()
            || terms.options.keys().any(|key| !training.contains(key))
        {
            return None;
        }
        for (key, d) in &terms.groups {
            if self.branches.as_ref()?.origin(&d.track, &d.anchor, key)? != d.rank
                || self.tracks.get(&d.track)?.rows.len() != d.limits.len()
                || d.limits.len() != d.changes.len()
                || d.event.is_empty()
                || d.source.is_empty()
                || d.items.windows(2).any(|w| w[0] >= w[1])
                || d.items.iter().any(|item| !terms.options.contains_key(item))
                || d.limits
                    .iter()
                    .zip(&d.changes)
                    .any(|(&n, &c)| c == 0 || c > n || n > d.items.len())
            {
                return None;
            }
        }
        self.ranked_selection = Some(terms);
        Some(())
    }

    pub(super) fn ranked_selection(
        &self,
        ranks: &[(String, usize)],
        total: usize,
        q: Observation,
    ) -> Option<Value> {
        let training = self.equipment_training(ranks, q.training)?;
        let known = training["contributors"].as_object()?;
        let bonus = self.levels.get(total.checked_sub(1)?)?.bonus;
        self.ranked_selection.as_ref()?.resolve(
            ranks,
            bonus,
            |k| known.contains_key(k),
            q.selections,
            q.exchange,
        )
    }
}

fn choices(rows: Picks) -> Option<BTreeMap<String, BTreeSet<String>>> {
    let mut by_source = BTreeMap::new();
    for (source, items) in rows {
        let n = items.len();
        let distinct: BTreeSet<_> = items.into_iter().collect();
        if n == 0 || n != distinct.len() || by_source.insert(source, distinct).is_some() {
            return None;
        }
    }
    Some(by_source)
}

impl Domains {
    fn resolve(
        &self,
        ranks: &[(String, usize)],
        bonus: i32,
        trained: impl Fn(&str) -> bool,
        picks: Picks,
        change: Option<Exchange>,
    ) -> Option<Value> {
        let before = choices(picks)?;
        let mut changed = BTreeSet::new();
        let after;
        let selected = if let Some(request) = &change {
            after = choices(request.after.clone())?;
            if !before.keys().eq(after.keys()) {
                return None;
            }
            &after
        } else {
            &before
        };
        let mut groups = BTreeMap::new();
        let mut contributors: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (key, rule) in &self.groups {
            let Some((_, rank)) = ranks.iter().find(|(t, _)| t == &rule.track) else {
                continue;
            };
            if *rank < rule.rank {
                continue;
            }
            let ix = rank.checked_sub(1)?;
            let limit = *rule.limits.get(ix)?;
            let maximum = *rule.changes.get(ix)?;
            let eligible: BTreeSet<&str> = rule
                .items
                .iter()
                .map(String::as_str)
                .filter(|item| !rule.requires_training || trained(item))
                .collect();
            if let Some(picks) = selected.get(key) {
                let old = before.get(key)?;
                if [old, picks].iter().any(|set| {
                    set.len() != limit || set.iter().any(|k| !eligible.contains(k.as_str()))
                }) {
                    return None;
                }
                if picks != old {
                    if change.as_ref()?.event != rule.event
                        || picks.difference(old).count() > maximum
                    {
                        return None;
                    }
                    changed.insert(key);
                }
                for item in picks {
                    contributors.entry(item).or_default().push(key);
                }
            }
            groups.insert(key,json!({"track":rule.track,"limit":limit,"maximum":maximum,
                "event":rule.event,"source":rule.source,"eligible":eligible,"selected":selected.get(key)}));
        }
        if selected.keys().any(|key| !groups.contains_key(key))
            || (change.is_some() && changed.is_empty())
        {
            return None;
        }
        let grants: BTreeMap<_, _> = contributors
            .into_iter()
            .map(|(item, owners)| {
                (
                    item,
                    json!({"sources":owners,"definition":self.options[item]}),
                )
            })
            .collect();
        Some(json!({"bonus":bonus,"groups":groups,"grants":grants,"changed":changed}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remove_one_grant_only_when_permitted() {
        let group = json!({"track":"crew","anchor":"watch","rank":1,"limits":[1,2],"items":["a","b","c","d"],"requires_training":true,
            "event":"landfall","source":"port","changes":[1,1]});
        let d:Domains=serde_json::from_value(json!({"progression":"x","equipment_training":"y","groups":{"deck":group,"helm":group},"options":{"a":{},"b":{},"c":{},"d":{}}})).unwrap();
        let ranked = [("crew".into(), 2)];
        let nav = |a: &str, b: &str| {
            vec![
                ("deck".into(), vec![a.into(), b.into()]),
                ("helm".into(), vec!["a".into(), "b".into()]),
            ]
        };
        let test = |event: &str, a: &str, b: &str| {
            d.resolve(
                &ranked,
                1,
                |_| true,
                nav("a", "b"),
                Some(Exchange {
                    event: event.into(),
                    after: nav(a, b),
                }),
            )
        };
        assert!(test("night", "b", "c").is_none());
        assert!(test("landfall", "b", "a").is_none());
        assert!(test("landfall", "c", "d").is_none());
        assert!(d
            .resolve(&ranked, 1, |k| k != "a", nav("b", "c"), None)
            .is_none());
        let out = test("landfall", "b", "c").unwrap();
        assert_eq!(out["changed"], json!(["deck"]));
        assert_eq!(out["grants"]["a"]["sources"], json!(["helm"]));
        assert_eq!(out["grants"]["b"]["sources"], json!(["deck", "helm"]));
    }
}
