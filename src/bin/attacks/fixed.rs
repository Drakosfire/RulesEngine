//! An earned occurrence can supply an independent, cumulative list.
//! The same choice can have multiple sources. Never touch ordinary capacity.
use super::{json, BTreeMap, BTreeSet, Deserialize, Digest, Progression, Sha256, Value};
const PIN: &str = "a7d701c81e5c3e069b3bd62e0b5c0bbe39f6f06e885ca2b9503fdb93b718a95a";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Grant {
    track: String,
    anchor: String,
    source: String,
    rank: usize,
    choice: String,
}

impl Progression {
    pub fn attach_fixed(&mut self, raw: &str, rank_digest: &str) -> Option<()> {
        if format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN || self.fixed.is_some() {
            return None;
        }
        let mut program: Value = serde_json::from_str(raw).ok()?;
        if program["schema"] != "h4.action/1"
            || program["held"] != json!([])
            || program["ports"].as_object()?.len() != 1
            || program["ports"]["fixed_choices"]["progression"] != rank_digest
        {
            return None;
        }
        let grants: Vec<Grant> =
            serde_json::from_value(program["ports"]["fixed_choices"]["entries"].take()).ok()?;
        let mut seen = BTreeSet::new();
        for g in &grants {
            let first = self
                .branches
                .as_ref()?
                .origin(&g.track, &g.anchor, &g.source)?;
            if !(first..=self.tracks.get(&g.track)?.rows.len()).contains(&g.rank)
                || !seen.insert((&g.source, &g.choice))
            {
                return None;
            }
            self.selection.as_ref()?.label(&g.track, &g.choice)?;
        }
        if grants.is_empty() {
            return None;
        }
        self.fixed = Some(grants);
        Some(())
    }

    pub(super) fn fixed_choices(
        &self,
        ranks: &[(String, usize)],
        observations: &[(String, String)],
    ) -> Option<Value> {
        let schedule = self.branches.as_ref()?.lookup(ranks, observations)?;
        let mut result = BTreeMap::new();
        for (key, rank) in ranks {
            let earned = &schedule[key];
            let mut list = Vec::new();
            for grant in self
                .fixed
                .as_ref()?
                .iter()
                .filter(|g| &g.track == key && g.rank <= *rank)
            {
                // Repeated occurrences do not duplicate an always-present grant.
                let Some(feature) = earned["occurrences"]
                    .as_array()?
                    .iter()
                    .find(|e| e["anchor"] == grant.anchor)
                else {
                    continue;
                };
                let label = self.selection.as_ref()?.label(key, &grant.choice)?;
                list.push(
                    json!({"source":grant.source,"title":feature["title"],"owner":feature["owner"],
                    "rank":grant.rank,"choice":grant.choice,"label":label}),
                );
            }
            result.insert(key, json!({"pending":earned["pending"],"entries":list}));
        }
        Some(json!(result))
    }
}
