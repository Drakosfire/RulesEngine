//! Resolve axis training once, retaining independent contributing sources.
use super::{json, BTreeMap, BTreeSet, Deserialize, Track, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Profile {
    pub(super) axes: Vec<String>,
    limit: usize,
    initial: BTreeMap<String, Initial>,
    grants: BTreeMap<String, Grant>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Initial {
    source: String,
    axes: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    owner: String,
    rank: usize,
    axes: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observation {
    first: Option<String>,
    scores: BTreeMap<String, usize>,
}

impl Profile {
    pub(super) fn validate(&self, tracks: &BTreeMap<String, Track>) -> Option<()> {
        let ordered = |v: &[String]| !v.is_empty() && v.windows(2).all(|w| w[0] < w[1]);
        let known =
            |v: &[String]| ordered(v) && v.iter().all(|k| self.axes.binary_search(k).is_ok());
        let mut sources = BTreeSet::new();
        if !ordered(&self.axes)
            || self.axes.iter().any(|s| s.trim().is_empty())
            || self.limit != 1
            || !self.initial.keys().eq(tracks.keys())
        {
            return None;
        }
        for group in self.initial.values() {
            if group.source.trim().is_empty()
                || !sources.insert(&group.source)
                || !known(&group.axes)
            {
                return None;
            }
        }
        for (source, grant) in &self.grants {
            if source.trim().is_empty()
                || !sources.insert(source)
                || grant.rank == 0
                || grant.rank > tracks.get(&grant.owner)?.rows.len()
                || !known(&grant.axes)
            {
                return None;
            }
        }
        Some(())
    }

    pub(super) fn lookup(
        &self,
        ranks: &[(String, usize)],
        input: &Observation,
        offsets: &[i32],
        bonus: i32,
    ) -> Option<Value> {
        let mut scores = BTreeMap::new();
        for (key, n) in &input.scores {
            self.axes.binary_search(key).ok()?;
            scores.insert(key, *offsets.get(n.checked_sub(1)?)?);
        }
        let Some(first) = &input.first else {
            return Some(json!({"hold":"initial_source"}));
        };
        let local: BTreeMap<_, _> = ranks.iter().map(|(s, n)| (s, *n)).collect();
        local.get(first)?;
        let start = self.initial.get(first)?;
        let mut result = BTreeMap::new();
        for axis in &self.axes {
            let mut sources = BTreeMap::new();
            if start.axes.contains(axis) {
                sources.insert(&start.source, first);
            }
            for (source, g) in &self.grants {
                if local.get(&g.owner).is_some_and(|n| *n >= g.rank) && g.axes.contains(axis) {
                    sources.insert(source, &g.owner);
                }
            }
            let add = if sources.is_empty() { 0 } else { bonus };
            let value = match scores.get(axis) {
                Some(score) => Some(score.checked_add(add)?),
                None => None,
            };
            result.insert(axis, json!({"sources":sources,"value":value}));
        }
        Some(json!({"values":result}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Value {
        json!({"axes":["hearing","sight"],"limit":1,
     "initial":{"pilot":{"source":"origin","axes":["sight"]},"scout":{"source":"search","axes":["hearing"]}},
     "grants":{"guide":{"owner":"scout","rank":2,"axes":["hearing","sight"]}}})
    }
    fn tracks() -> BTreeMap<String, Track> {
        serde_json::from_value(
            json!({"pilot":{"table":"A","rows":[{},{}]},"scout":{"table":"B","rows":[{},{}]}}),
        )
        .unwrap()
    }
    #[test]
    fn separate_sources_one_bonus() {
        let p: Profile = serde_json::from_value(sample()).unwrap();
        p.validate(&tracks()).unwrap();
        let rows = [("pilot".into(), 1), ("scout".into(), 2)];
        let mut input = Observation {
            first: Some("pilot".into()),
            scores: BTreeMap::from([("sight".into(), 2)]),
        };
        let run = |o: &Observation| p.lookup(&rows, o, &[-2, 3], 5);
        let out = run(&input).unwrap();
        assert_eq!(
            out["values"]["sight"],
            json!({"sources":{"origin":"pilot","guide":"scout"},"value":8})
        );
        assert_eq!(
            out["values"]["hearing"],
            json!({"sources":{"guide":"scout"},"value":null})
        );
        input.first = Some("scout".into());
        assert_eq!(
            run(&input).unwrap()["values"]["sight"]["sources"],
            json!({"guide":"scout"})
        );
        input.first = Some("absent".into());
        assert!(run(&input).is_none());
        input.first = None;
        assert_eq!(run(&input), Some(json!({"hold":"initial_source"})));
        input.scores.insert("sight".into(), 3);
        assert!(run(&input).is_none());
    }
    #[test]
    fn invalid_profile() {
        for (ptr, bad) in [
            ("/limit", json!(2)),
            ("/axes", json!(["sight"])),
            ("/initial/pilot/source", json!("guide")),
            ("/grants/guide/owner", json!("other")),
            ("/grants/guide/rank", json!(0)),
            ("/grants/guide/rank", json!(3)),
            ("/grants/guide/axes", json!(["sight", "sight"])),
        ] {
            let mut v = sample();
            *v.pointer_mut(ptr).unwrap() = bad;
            let p: Profile = serde_json::from_value(v).unwrap();
            assert!(p.validate(&tracks()).is_none(), "{ptr}");
        }
    }
}
