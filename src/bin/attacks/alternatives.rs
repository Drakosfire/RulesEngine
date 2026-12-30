//! Resolve witnessed choices below earned headings. Silence is not a selection.
use super::{json, BTreeMap, BTreeSet, Deserialize, Digest, Progression, Sha256, Value};
const PIN: &str = "cf5cd818124bcef72c0fbfcc3f3cf61b8b734413b7f9f86f7ceac247555d0f75";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Consequence {
    option: String,
    anchor: String,
    rank: usize,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Group {
    track: String,
    owner: String,
    anchor: String,
    rank: usize,
    count: usize,
    options: BTreeMap<String, String>,
    consequences: BTreeMap<String, Consequence>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inquiry {
    branches: Vec<(String, String)>,
    picks: Vec<(String, Vec<String>)>,
}

impl Progression {
    pub fn attach_alternatives(&mut self, raw: &str, rank_digest: &str) -> Option<()> {
        if format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN || self.alternatives.is_some() {
            return None;
        }
        let mut p: Value = serde_json::from_str(raw).ok()?;
        if p["schema"] != "h4.action/1"
            || p["held"] != json!([])
            || p["ports"].as_object()?.len() != 1
            || p["ports"]["alternatives"]["progression"] != rank_digest
        {
            return None;
        }
        let groups: BTreeMap<String, Group> =
            serde_json::from_value(p["ports"]["alternatives"]["groups"].take()).ok()?;
        self.admit_groups(groups)
    }

    fn admit_groups(&mut self, groups: BTreeMap<String, Group>) -> Option<()> {
        if groups.is_empty() || self.alternatives.is_some() {
            return None;
        }
        let schedule = self.branches.as_ref()?;
        let mut seen = BTreeSet::new();
        for (id, g) in &groups {
            if g.count == 0
                || g.count >= g.options.len()
                || !seen.insert(id)
                || schedule.origin(&g.track, &g.anchor, id)? != g.rank
                || g.owner.is_empty()
            {
                return None;
            }
            for (key, label) in &g.options {
                if label.trim().is_empty()
                    || !seen.insert(key)
                    || schedule.origin(&g.track, &g.anchor, key)? != g.rank
                {
                    return None;
                }
            }
            for (key, item) in &g.consequences {
                if !seen.insert(key)
                    || !g.options.contains_key(&item.option)
                    || item.rank <= g.rank
                    || schedule.origin(&g.track, &item.anchor, key)? != item.rank
                {
                    return None;
                }
            }
        }
        self.alternatives = Some(groups);
        Some(())
    }

    pub(super) fn alternatives(&self, ranks: &[(String, usize)], query: &Inquiry) -> Option<Value> {
        let schedule = self.branches.as_ref()?.lookup(ranks, &query.branches)?;
        let mut picks = BTreeMap::new();
        for (id, values) in &query.picks {
            if picks.insert(id, values).is_some() {
                return None;
            }
        }
        let mut result = BTreeMap::new();
        for (id, g) in self.alternatives.as_ref()? {
            let Some(track) = schedule.get(&g.track) else {
                continue;
            };
            let entries = track["occurrences"].as_array()?;
            let level = ranks.iter().find(|(key, _)| key == &g.track)?.1;
            let title = |anchor: &str, rank: usize| {
                entries
                    .iter()
                    .find(|e| {
                        e["anchor"] == anchor
                            && e["owner"] == g.owner
                            && e["rank"] == rank
                            && e["repeat"] == false
                    })?
                    .get("title")?
                    .as_str()
            };
            if level < g.rank || (g.owner != g.track && track["selected"] != g.owner) {
                continue;
            }
            let selected = picks.remove(id);
            let mut chosen = BTreeSet::new();
            if let Some(values) = selected {
                if values.len() != g.count
                    || !values
                        .iter()
                        .all(|k| g.options.contains_key(k) && chosen.insert(k))
                {
                    return None;
                }
            }
            let mut qualified = BTreeMap::new();
            for (key, item) in &g.consequences {
                if item.rank <= level && chosen.contains(&item.option) {
                    qualified.insert(
                        key,
                        json!({"rank":item.rank,"option":item.option,
                        "title":title(&item.anchor,item.rank)?}),
                    );
                }
            }
            let selected = selected.map(|_| chosen);
            result.insert(id,json!({"track":g.track,"owner":g.owner,"rank":g.rank,"title":title(&g.anchor,g.rank)?,
                "count":g.count,"options":g.options,"selected":selected,"qualified":qualified}));
        }
        picks.is_empty().then(|| json!(result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Progression, Value) {
        let profile = json!({
            "aggregate":"sum","levels":[{"threshold":0,"bonus":1},{"threshold":4,"bonus":2},{"threshold":7,"bonus":3}],
            "tracks":{"crew":{"table":"fleet","rows":[{},{},{}]}},
            "branches":{"crew":{"at":2,"choice":"station","branches":{"maritime":"Maritime"},
             "definitions":{
             "a":{"title":"Choose service","owner":"crew","rank":2,"refs":["station"]},
             "b":{"title":"Training","owner":"maritime","rank":2,"refs":["posts","helm","rig","chart"]},
             "c":{"title":"Course","owner":"maritime","rank":3,"refs":["navigator"]}},
             "entries":[{"rank":2,"index":0,"mode":"first","anchors":["a","b"],"label":"Join"},
                        {"rank":3,"index":0,"mode":"branch","anchors":["c"],"label":"Course"}]
            }}
        });
        let groups = json!({"posts":{"track":"crew","owner":"maritime","anchor":"b","rank":2,"count":2,
            "options":{"helm":"Steer","rig":"Sail","chart":"Read"},
            "consequences":{"navigator":{"rank":3,"anchor":"c","option":"chart"}}}});
        (Progression::parse(profile).unwrap(), groups)
    }
    #[test]
    fn observed_branch_controls_later_access() {
        let (mut p, g) = fixture();
        let mut q =
            json!({"ranks":[["crew",3]],"total":3,"alternatives":{"branches":[],"picks":[]}});
        assert!(p.lookup(q.clone()).is_none());
        p.admit_groups(serde_json::from_value(g).unwrap()).unwrap();
        assert_eq!(p.lookup(q.clone()), Some(json!({})));
        q["alternatives"]["branches"] = json!([["crew", "maritime"]]);
        let pending = p.lookup(q.clone()).unwrap();
        assert_eq!(pending["posts"]["selected"], Value::Null);
        assert_eq!(pending["posts"]["qualified"], json!({}));
        q["alternatives"]["picks"] = json!([["posts", ["rig", "chart"]]]);
        let row = p.lookup(q.clone()).unwrap();
        assert_eq!(row["posts"]["selected"], json!(["chart", "rig"]));
        assert_eq!(row["posts"]["qualified"]["navigator"]["option"], "chart");
        q["ranks"] = json!([["crew", 2]]);
        q["total"] = json!(2);
        assert_eq!(
            p.lookup(q.clone()).unwrap()["posts"]["qualified"],
            json!({})
        );
        q["alternatives"]["branches"] = json!([]);
        assert!(p.lookup(q).is_none());
    }
    #[test]
    fn check_all_observations_before_returning() {
        let (mut p, g) = fixture();
        p.admit_groups(serde_json::from_value(g).unwrap()).unwrap();
        for picks in [
            json!([["posts", []]]),
            json!([["posts", ["helm", "helm"]]]),
            json!([["posts", ["helm", "unknown"]]]),
            json!([["posts", ["helm"]]]),
            json!([["posts", ["helm", "rig"]], ["posts", ["rig", "chart"]]]),
            json!([["bad", ["helm", "rig"]]]),
        ] {
            let q = json!({"ranks":[["crew",3]],"total":3,
                    "alternatives":{"branches":[["crew","maritime"]],"picks":picks}});
            assert!(p.lookup(q).is_none());
        }
    }
}
