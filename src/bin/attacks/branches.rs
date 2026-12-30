//! Occurrences follow each source's local clock. A known option is never an actor choice.
use super::{json, BTreeMap, BTreeSet, Deserialize, Track, Value};

#[derive(Deserialize)]
#[serde(transparent)]
pub(super) struct Schedules(BTreeMap<String, Schedule>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Schedule {
    at: usize,
    choice: String,
    branches: BTreeMap<String, String>,
    definitions: BTreeMap<String, Definition>,
    entries: Vec<Occurrence>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    rank: usize,
    title: String,
    owner: String,
    refs: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Occurrence {
    rank: usize,
    index: usize,
    label: String,
    mode: String,
    anchors: Vec<String>,
}

impl Schedules {
    pub(super) fn origin(&self, track: &str, anchor: &str, source: &str) -> Option<usize> {
        let d = self.0.get(track)?.definitions.get(anchor)?;
        d.refs.iter().any(|r| r == source).then_some(d.rank)
    }
    pub(super) fn validate(&self, tracks: &BTreeMap<String, Track>) -> Option<()> {
        if !self.0.keys().eq(tracks.keys()) {
            return None;
        }
        let mut branches = BTreeSet::new();
        let mut references = BTreeSet::new();
        for (key, schedule) in &self.0 {
            let max = tracks.get(key)?.rows.len();
            if !(1..=max).contains(&schedule.at) || schedule.branches.len() != 1 {
                return None;
            }
            let (branch, label) = schedule.branches.first_key_value()?;
            if tracks.contains_key(branch)
                || branch.is_empty()
                || label.trim().is_empty()
                || !branches.insert(branch)
            {
                return None;
            }
            let mut found = false;
            let mut conditional = false;
            for (position, d) in &schedule.definitions {
                if position.is_empty()
                    || d.title.trim().is_empty()
                    || !(1..=max).contains(&d.rank)
                    || d.refs.is_empty()
                {
                    return None;
                }
                if &d.owner != key {
                    if &d.owner != branch || d.rank < schedule.at {
                        return None;
                    }
                    conditional = true;
                }
                for r in &d.refs {
                    if r.is_empty() || !references.insert(r) {
                        return None;
                    }
                    if r == &schedule.choice {
                        if &d.owner != key || d.rank != schedule.at {
                            return None;
                        }
                        found = true;
                    }
                }
            }
            let mut used = BTreeSet::new();
            let mut prior = (0, 0);
            for e in &schedule.entries {
                if e.label.trim().is_empty()
                    || e.anchors.is_empty()
                    || e.rank < prior.0
                    || e.index != if e.rank == prior.0 { prior.1 } else { 0 }
                {
                    return None;
                }
                prior = (e.rank, e.index.checked_add(1)?);
                let mut local = false;
                for a in &e.anchors {
                    let d = schedule.definitions.get(a)?;
                    if &d.owner == key {
                        if local {
                            return None;
                        }
                        local = true;
                    }
                    if used.insert(a) {
                        if e.rank != d.rank || e.mode == "repeat" {
                            return None;
                        }
                    } else if &d.owner != key
                        || e.rank <= d.rank
                        || e.rank > max
                        || e.mode != "repeat"
                    {
                        return None;
                    }
                }
                if !matches!(
                    (local, e.mode.as_str()),
                    (true, "first" | "repeat") | (false, "branch")
                ) {
                    return None;
                }
            }
            if !found || !conditional || used.len() != schedule.definitions.len() {
                return None;
            }
        }
        Some(())
    }

    // Expose the local domain independently of any actor observations.
    // Even a singleton domain never implies a selection.
    pub(super) fn options(&self, ranks: &[(String, usize)]) -> Option<Value> {
        let mut choices = BTreeMap::new();
        for (key, rank) in ranks {
            let schedule = self.0.get(key)?;
            if *rank >= schedule.at {
                choices.insert(key, &schedule.branches);
            }
        }
        Some(json!(choices))
    }

    pub(super) fn lookup(
        &self,
        ranks: &[(String, usize)],
        observations: &[(String, String)],
    ) -> Option<Value> {
        let mut picks = BTreeMap::new();
        for (source, option) in observations {
            if picks.insert(source, option).is_some() {
                return None;
            }
        }
        let mut result = BTreeMap::new();
        for (key, rank) in ranks {
            let schedule = self.0.get(key)?;
            let picked = picks.remove(key);
            let due = *rank >= schedule.at;
            if picked.is_some_and(|p| !due || !schedule.branches.contains_key(p)) {
                return None;
            }
            let mut occurrences = Vec::new();
            for e in schedule.entries.iter().take_while(|e| e.rank <= *rank) {
                for pos in &e.anchors {
                    let d = schedule.definitions.get(pos)?;
                    if &d.owner == key || picked == Some(&d.owner) {
                        occurrences.push(json!({"rank":e.rank,"index":e.index,"anchor":pos,"title":d.title,"owner":d.owner,"repeat":e.mode=="repeat"}));
                    }
                }
            }
            result.insert(key,json!({"at":schedule.at,"pending":due && picked.is_none(),"selected":picked,"occurrences":occurrences}));
        }
        picks.is_empty().then(|| json!(result))
    }
}
#[cfg(test)]
mod tests {
    use super::super::Progression;
    use super::*;
    fn example() -> Value {
        let mut profile = json!({"aggregate":"sum","levels":[{"threshold":0,"bonus":1},{"threshold":4,"bonus":2},{"threshold":7,"bonus":3}],"tracks":{},"branches":{}});
        for k in ["west", "east"] {
            let branch = format!("{k}-blue");
            let choice = format!("{k}-choice");
            profile["tracks"][k] = json!({"table":k,"rows":[{},{},{}]});
            profile["branches"][k] = json!({
                "at":2,"choice":choice,"branches":{(branch.clone()):"Blue"},
                "definitions":{
                    "a":{"title":"Survey","rank":2,"refs":[choice],"owner":k},
                    "b":{"title":"Survey","rank":2,"refs":[format!("{k}-echo")],"owner":branch}
                },
                "entries":[
                    {"rank":2,"index":0,"mode":"first","anchors":["a","b"],"label":"Survey"},
                    {"rank":3,"index":0,"mode":"repeat","anchors":["a"],"label":"Again"}
                ]
            });
        }
        profile
    }

    #[test]
    fn options_use_local_rank_and_preserve_occurrences() {
        let p = Progression::parse(example()).unwrap();
        let mut q = json!({"ranks":[["west",1],["east",2]],"total":3,"branch_options":true});
        assert_eq!(
            p.lookup(q.clone()),
            Some(json!({"east":{"east-blue":"Blue"}}))
        );
        q["branch_options"] = json!(false);
        assert!(p.lookup(q.clone()).is_none());
        q["branch_options"] = json!(true);
        q["branches"] = json!([]);
        assert!(p.lookup(q.clone()).is_none());
        q.as_object_mut().unwrap().remove("branch_options");
        assert_eq!(p.lookup(q.clone()).unwrap()["east"]["pending"], true);
        q["branches"] = json!([["east", "east-blue"]]);
        let selected = p.lookup(q).unwrap();
        let items = &selected["east"]["occurrences"];
        assert_eq!(items[0]["index"], items[1]["index"]);
        assert_ne!(items[0]["anchor"], items[1]["anchor"]);
    }

    #[test]
    fn conditional_milestones() {
        let p = Progression::parse(example()).unwrap();
        let query = |branches: Value| {
            p.lookup(json!({"ranks":[["west",1],["east",2]],"total":3,"branches":branches}))
        };
        let pending = query(json!([])).unwrap();
        assert_eq!(pending["west"]["pending"], false);
        assert_eq!(pending["east"]["pending"], true);
        assert_eq!(pending["east"]["occurrences"].as_array().unwrap().len(), 1);
        let selected = query(json!([["east", "east-blue"]])).unwrap();
        assert_eq!(selected["east"]["occurrences"][1]["owner"], "east-blue");
        assert_eq!(selected["east"]["pending"], false);
        for bad in [
            json!([["west", "west-blue"]]),
            json!([["east", "west-blue"]]),
            json!([["east", "east-blue"], ["east", "east-blue"]]),
            json!([["none", "none"]]),
            json!(null),
        ] {
            assert!(query(bad).is_none());
        }
        let repeated = p
            .lookup(json!({"ranks":[["east",3]],"total":3,"branches":[]}))
            .unwrap();
        assert_eq!(repeated["east"]["occurrences"][1]["repeat"], true);
        assert_eq!(repeated["east"]["occurrences"][1]["rank"], 3);
    }

    #[test]
    fn fixed_choices_follow_earned_sources_and_local_rank() {
        let mut model = Progression::parse(example()).unwrap();
        let q = json!({"ranks":[["east",2],["west",1]],"total":3,"fixed_choices":[]});
        assert!(model.lookup(q.clone()).is_none());
        model.selection=Some(serde_json::from_value(json!({"labels":{"a":"Flare","b":"Glow"},"sources":{"east":{"prepared":"Cost","requires_collection":false,"options":{},"holds":{}}}})).unwrap());
        model.fixed = Some(
            serde_json::from_value(json!([
                {"track":"east","anchor":"a","rank":2,"source":"east-choice","choice":"a"},
                {"track":"east","anchor":"b","rank":2,"source":"east-echo","choice":"a"},
                {"track":"east","anchor":"b","rank":3,"source":"east-echo","choice":"b"}
            ]))
            .unwrap(),
        );
        let pending = model.lookup(q.clone()).unwrap();
        assert_eq!(pending["east"]["pending"], true);
        assert_eq!(pending["east"]["entries"].as_array().unwrap().len(), 1);
        assert_eq!(pending["west"]["entries"], json!([]));
        let mut selected = q;
        selected["fixed_choices"] = json!([["east", "east-blue"]]);
        let r = model.lookup(selected.clone()).unwrap();
        assert_eq!(r["east"]["entries"].as_array().unwrap().len(), 2);
        assert_eq!(r["east"]["entries"][1]["label"], "Flare");
        assert_eq!(r["east"]["entries"][1]["source"], "east-echo");
        selected["ranks"] = json!([["east", 3]]);
        let last = model.lookup(selected.clone()).unwrap();
        assert_eq!(last["east"]["entries"].as_array().unwrap().len(), 3);
        assert_eq!(last["east"]["entries"][2]["label"], "Glow");
        selected["fixed_choices"] = json!([["east", "west-blue"]]);
        assert!(model.lookup(selected).is_none());
    }

    #[test]
    fn rejects_invalid_schedule() {
        for path in [
            "/at",
            "/entries/0/rank",
            "/definitions/b/rank",
            "/entries/1/index",
        ] {
            let mut v = example();
            *v["branches"]["east"].pointer_mut(path).unwrap() = json!(4);
            assert!(Progression::parse(v).is_none());
        }
        let mut v = example();
        v["branches"]["east"]["definitions"]["b"]["owner"] = json!("west");
        assert!(Progression::parse(v).is_none());
    }
}
