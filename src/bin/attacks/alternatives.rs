//! Resolve witnessed choices below earned headings. Silence is not a selection.
use super::{json, BTreeMap, BTreeSet, Deserialize, Digest, Progression, Sha256, Value};
pub(super) const PIN: &str = "b9c00f26b6e3ef78370a5e8e38a76fe7d57ae979d7c8798c7bd73c8901c3bc2f";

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
    replace: Option<BTreeMap<String, String>>,
}

impl Group {
    pub(super) fn contains(&self, track: &str, option: &str) -> bool {
        self.track == track && self.options.contains_key(option)
    }
}

type Observations = Vec<(String, Vec<String>)>;

#[derive(Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub(super) enum Inquiry {
    Snapshot {
        branches: Vec<(String, String)>,
        picks: Observations,
    },
    // Both endpoints belong to one earned schedule. Never infer an event from edits.
    Compare {
        branches: Vec<(String, String)>,
        event: String,
        before: Observations,
        after: Observations,
    },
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
                || g.replace.as_ref().is_some_and(|events| {
                    g.count != 1
                        || g.options.len() != 2
                        || events.is_empty()
                        || events
                            .iter()
                            .any(|(k, v)| k.trim().is_empty() || v.trim().is_empty())
                })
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
        let schedules = self.branches.as_ref()?;
        match query {
            Inquiry::Snapshot { branches, picks } => {
                self.decisions(ranks, &schedules.lookup(ranks, branches)?, picks)
            }
            Inquiry::Compare {
                branches,
                event,
                before,
                after,
            } => {
                let schedule = schedules.lookup(ranks, branches)?;
                let old = self.decisions(ranks, &schedule, before)?;
                let new = self.decisions(ranks, &schedule, after)?;
                let mut changed = BTreeMap::new();
                for (id, row) in new.as_object()? {
                    let a = &old[id]["selected"];
                    let b = &row["selected"];
                    if a == b {
                        continue;
                    }
                    // Adding or forgetting an observation is a correction, never a swap.
                    a.as_array()?;
                    b.as_array()?;
                    let source = self
                        .alternatives
                        .as_ref()?
                        .get(id)?
                        .replace
                        .as_ref()?
                        .get(event)?;
                    changed.insert(id, json!({"source":source,"before":a,"after":b}));
                }
                (!changed.is_empty())
                    .then(|| json!({"event":event,"changed":changed,"decisions":new}))
            }
        }
    }

    fn decisions(
        &self,
        ranks: &[(String, usize)],
        schedule: &Value,
        observations: &Observations,
    ) -> Option<Value> {
        let mut picks = BTreeMap::new();
        for (id, values) in observations {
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
            let mut row = json!({"track":g.track,"owner":g.owner,"rank":g.rank,"title":title(&g.anchor,g.rank)?,
                "count":g.count,"options":g.options,"selected":selected,"qualified":qualified});
            if let Some(events) = &g.replace {
                row["replace"] = json!(events);
            }
            result.insert(id, row);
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
    fn changes_require_a_witness_and_recompute_dependent_choices() {
        let (mut p, mut g) = fixture();
        g["posts"]["count"] = json!(1);
        g["posts"]["options"].as_object_mut().unwrap().remove("rig");
        g["posts"]["replace"] = json!({"finish_watch":"watch","finish_voyage":"voyage"});
        p.admit_groups(serde_json::from_value(g).unwrap()).unwrap();
        let q = json!({"ranks":[["crew",3]],"total":3,"alternatives":{
            "branches":[["crew","maritime"]],"event":"finish_watch","before":[["posts",["helm"]]],"after":[["posts",["chart"]]]}});
        let answer = p.lookup(q.clone()).unwrap();
        assert_eq!(
            answer["changed"]["posts"],
            json!({"before":["helm"],"after":["chart"],"source":"watch"})
        );
        assert_eq!(
            answer["decisions"]["posts"]["qualified"]["navigator"]["option"],
            "chart"
        );
        let mut reverse = q.clone();
        reverse["alternatives"]["before"] = q["alternatives"]["after"].clone();
        reverse["alternatives"]["after"] = q["alternatives"]["before"].clone();
        reverse["alternatives"]["event"] = json!("finish_voyage");
        assert_eq!(
            p.lookup(reverse).unwrap()["decisions"]["posts"]["qualified"],
            json!({})
        );
        for (k, v) in [
            ("branches", json!([])),
            ("event", json!("watch")),
            ("event", Value::Null),
            ("before", json!([])),
            ("after", json!([])),
            ("after", json!([["posts", ["helm"]]])),
            ("before", json!([["posts", ["rig"]]])),
            ("picks", json!([])),
        ] {
            let mut bad = q.clone();
            bad["alternatives"][k] = v;
            assert!(p.lookup(bad).is_none());
        }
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
