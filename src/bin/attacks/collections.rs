//! Local additions to a shared collection. Check complete bundles of picks
//! for observed windows only. An absent bundle supplies no membership.
use super::{json, BTreeMap, BTreeSet, Deserialize, Digest, Progression, Sha256, Value};
const PIN: &str = "573990fc4a8f7ce5448200075d695c5c02394f023359ec95b96257211a31db8d";

#[derive(Deserialize, PartialEq, Eq, PartialOrd, Ord, Clone, Copy)]
#[serde(rename_all = "snake_case")]
enum Trigger {
    Entry,
    Advance,
    HigherTier,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rule {
    track: String,
    anchor: String,
    subject: String,
    object: String,
    at: usize,
    trigger: Trigger,
    count: usize,
    ceiling: Option<u32>,
    allowed: Option<BTreeSet<String>>,
    #[serde(default)]
    optional: bool,
    simultaneous: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Inquiry {
    source: String,
    branches: Vec<(String, String)>,
    #[serde(default)]
    picks: Vec<(usize, String, Vec<String>)>,
}

impl Progression {
    pub fn attach_collections(&mut self, raw: &str, rank_digest: &str) -> Option<()> {
        if format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN || self.collections.is_some() {
            return None;
        }
        let mut program: Value = serde_json::from_str(raw).ok()?;
        if program["schema"] != "h4.action/1"
            || program["held"] != json!([])
            || program["ports"].as_object()?.len() != 1
            || program["ports"]["collections"]["progression"] != rank_digest
        {
            return None;
        }
        let rules: Vec<Rule> =
            serde_json::from_value(program["ports"]["collections"]["entries"].take()).ok()?;
        let mut seen = BTreeSet::new();
        for r in &rules {
            let first = self
                .branches
                .as_ref()?
                .origin(&r.track, &r.anchor, &r.subject)?;
            if !(first..=self.tracks.get(&r.track)?.rows.len()).contains(&r.at)
                || r.count == 0
                || r.object.is_empty()
                || r.ceiling == Some(0)
                || !seen.insert((&r.track, &r.subject, r.trigger))
                || match r.trigger {
                    Trigger::HigherTier => r.simultaneous.as_deref() != Some("unresolved"),
                    _ => r.simultaneous.is_some(),
                }
            {
                return None;
            }
        }
        if rules.is_empty() {
            return None;
        }
        self.collections = Some(rules);
        Some(())
    }

    pub(super) fn collection(&self, ranks: &[(String, usize)], query: &Inquiry) -> Option<Value> {
        let key = &query.source;
        let rank = ranks.iter().find(|(k, _)| k == key)?.1;
        let schedule = self.branches.as_ref()?.lookup(ranks, &query.branches)?;
        let earned = &schedule[key];
        let rows = self.tracks.get(key)?.rows.get(..rank)?;
        let pools = self.pools.as_ref()?;
        let local = BTreeMap::from([(key.clone(), rows.last()?)]);
        let menu = self.selection.as_ref()?.lookup(pools, &local)?;
        let options = menu["sources"][key]["options"].as_object()?;
        let mut observed = BTreeMap::new();
        for (at, source, picks) in &query.picks {
            if observed.insert((*at, source), picks).is_some() {
                return None;
            }
        }
        let mut seen = BTreeSet::new();
        let mut windows = Vec::new();
        let mut previous = 0;
        for (index, row) in rows.iter().enumerate() {
            let at = index + 1;
            let ceiling = pools.local_ceiling(key, row)?;
            for r in self
                .collections
                .as_ref()?
                .iter()
                .filter(|r| &r.track == key && r.at <= at)
            {
                let Some(feature) = earned["occurrences"].as_array()?.iter().find(|e| {
                    e["anchor"] == r.anchor && e["rank"].as_u64().is_some_and(|n| n <= at as u64)
                }) else {
                    continue;
                };
                match r.trigger {
                    Trigger::Entry if at != r.at => continue,
                    Trigger::HigherTier if ceiling <= previous => continue,
                    _ => {}
                }
                let unresolved = r.trigger == Trigger::HigherTier && at == r.at;
                let cap = r.ceiling.unwrap_or(ceiling).min(ceiling);
                let mut domain = BTreeSet::new();
                if !unresolved {
                    for (id, option) in options {
                        if option[2] == "collection"
                            && option[1].as_u64()? <= u64::from(cap)
                            && r.allowed
                                .as_ref()
                                .is_none_or(|allowed| allowed.contains(id))
                        {
                            domain.insert(id);
                        }
                    }
                    if domain.len() < r.count {
                        return None;
                    }
                }
                // One origin can have an unresolved trigger and an explicit
                // grant on the same rank. Only the explicit grant takes picks.
                let mut chosen = None;
                if !unresolved {
                    if let Some(picks) = observed.remove(&(at, &r.subject)) {
                        if picks.len() != r.count && !(r.optional && picks.is_empty()) {
                            return None;
                        }
                        for id in picks {
                            if !domain.contains(id) || !seen.insert((&r.object, id)) {
                                return None;
                            }
                        }
                        chosen = Some(picks);
                    }
                }
                windows.push(json!({"rank":at,"source":r.subject,"collection":r.object,
                    "owner":feature["owner"],"title":feature["title"],"count":r.count,
                    "optional":r.optional,"unresolved":unresolved,"ceiling":cap,
                    "eligible":domain,"chosen":chosen}));
            }
            previous = ceiling;
        }
        (!windows.is_empty() && observed.is_empty())
            .then(|| json!({"pending":earned["pending"],"windows":windows}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_sources_one_archive() {
        let mut p = Progression::parse(json!({
            "aggregate":"sum",
            "levels":[{"threshold":0,"bonus":1},{"threshold":3,"bonus":1},{"threshold":6,"bonus":1}],
            "tracks":{"guild":{"table":"prices","rows":[
                {"fee":"1","second":null,"third":null},
                {"fee":"1","second":"1","third":null},
                {"fee":"1","second":"1","third":"1"}]}},
            "pools":{"minimum":2,"rounding":"ceil_agreement",
                "sources":{"guild":{"fields":["fee","second","third"],"divisor":1}},
                "independent":{},"schedule":[[1,null,null],[1,1,null],[1,1,1]]},
            "branches":{"guild":{"at":2,"choice":"path","branches":{"blue":"Blue"},
                "definitions":{
                    "x":{"title":"Craft","rank":1,"refs":["join"],"owner":"guild"},
                    "z":{"title":"Path","rank":2,"refs":["path"],"owner":"guild"},
                    "y":{"title":"Study","rank":2,"refs":["study"],"owner":"blue"}},
                "entries":[{"rank":1,"index":0,"mode":"first","anchors":["x"],"label":"Craft"},
                    {"rank":2,"index":0,"mode":"first","anchors":["z","y"],"label":"Study"}]}},
            "selection":{"labels":{"a":"Rope","b":"Key","c":"Hammer"},
                "sources":{"guild":{"prepared":"fee","options":{"a":1,"b":2,"c":3},"requires_collection":true,"holds":{}}}}
        })).unwrap();
        let mut q =
            json!({"ranks":[["guild",3]],"total":3,"collection":{"source":"guild","branches":[]}});
        assert!(p.lookup(q.clone()).is_none());
        p.collections=Some(serde_json::from_value(json!([
            {"track":"guild","subject":"join","object":"archive","anchor":"x","at":1,"trigger":"entry","count":1},
            {"track":"guild","subject":"study","object":"archive","anchor":"y","at":2,"trigger":"entry","count":1},
            {"track":"guild","subject":"study","object":"archive","anchor":"y","at":2,"trigger":"higher_tier","count":1,
                "optional":true,"allowed":["c"],"simultaneous":"unresolved"}
        ])).unwrap());
        let pending = p.lookup(q.clone()).unwrap();
        assert_eq!(pending["pending"], true);
        assert_eq!(pending["windows"].as_array().unwrap().len(), 1);
        q["collection"]["branches"] = json!([["guild", "blue"]]);
        let active = p.lookup(q.clone()).unwrap();
        assert_eq!(active["windows"][2]["unresolved"], true);
        assert_eq!(active["windows"][2]["eligible"], json!([]));
        assert_eq!(active["windows"][3]["eligible"], json!(["c"]));
        assert!(active["windows"][3]["chosen"].is_null());
        q["collection"]["picks"] =
            json!([[3, "study", []], [1, "join", ["a"]], [2, "study", ["b"]]]);
        assert_eq!(
            p.lookup(q.clone()).unwrap()["windows"][3]["chosen"],
            json!([])
        );
        for bad in [
            json!([[1, "join", ["c"]]]),
            json!([[1, "join", ["a"]], [2, "study", ["a"]]]),
            json!([[2, "study", []]]),
            json!([[2, "study", ["a"]], [2, "study", ["b"]]]),
            json!([[3, "study", ["b"]]]),
            json!([[4, "study", ["c"]]]),
        ] {
            q["collection"]["picks"] = bad;
            assert!(p.lookup(q.clone()).is_none());
        }
    }
}
