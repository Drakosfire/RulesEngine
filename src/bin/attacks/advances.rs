//! Replay from an admitted assignment. Never accept host-calculated eligibility or totals.
use super::{
    elections::Elections, json, scores::Assignment, BTreeMap, Deserialize, Digest, Progression,
    Sha256, Value,
};

const PIN: &str = "dd51ebdbcbc5f747e7642230102c9cd3e0106437192c40d0a6189ae3277866d3";
type Scores = BTreeMap<String, usize>;
type Selection = (String, usize, String, Option<String>);
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Advances {
    allocation: String,
    elections: String,
    rules: BTreeMap<String, Rule>,
    selected: BTreeMap<String, String>,
    scheduled: BTreeMap<String, At>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    allowed: Vec<String>,
    cap: usize,
    patterns: Vec<Vec<usize>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct At {
    anchor: String,
    track: String,
    owner: String,
    rank: usize,
    label: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    starting: Value,
    owner: String,
    level: usize,
    branch: Option<String>,
    lineage: Option<String>,
    steps: Vec<(Selection, Option<Scores>)>,
    gains: Option<Vec<super::growth::Gain>>,
}

// Mutable JSON indexing would insert a phantom decision on completed histories.
fn pending_options(reply: &mut Value) -> Option<&mut serde_json::Map<String, Value>> {
    reply.get_mut("next")?.get_mut("allowed")?.as_object_mut()
}

impl Rule {
    fn grant(&self, mut values: Scores, delta: &Scores) -> Option<Scores> {
        let mut shape: Vec<_> = delta.values().copied().collect();
        shape.sort_unstable();
        if !self.patterns.contains(&shape) {
            return None;
        }
        for (axis, amount) in delta {
            if !self.allowed.contains(axis) {
                return None;
            }
            let n = values.get_mut(axis)?;
            *n = n.checked_add(*amount)?.min(self.cap).max(*n);
        }
        Some(values)
    }
    fn fixed(&self) -> Option<Scores> {
        let [shape] = self.patterns.as_slice() else {
            return None;
        };
        if shape.len() != self.allowed.len() || shape.windows(2).any(|v| v[0] != v[1]) {
            return None;
        }
        Some(
            self.allowed
                .iter()
                .cloned()
                .zip(shape.iter().copied())
                .collect(),
        )
    }
}

impl Advances {
    pub fn admit(raw: &str, allocation: &str, elections: &str) -> Option<Self> {
        if format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN {
            return None;
        }
        let mut v: Value = serde_json::from_str(raw).ok()?;
        let data: Self = serde_json::from_value(v["ports"]["advances"].take()).ok()?;
        (data.allocation == allocation && data.elections == elections).then_some(data)
    }
    pub fn lookup(
        &self,
        p: &Progression,
        a: &Assignment,
        e: &Elections,
        value: Value,
    ) -> Option<Value> {
        value.as_object()?;
        if value.get("gains").is_some_and(Value::is_null) {
            return None;
        }
        let h: History = serde_json::from_value(value).ok()?;
        let background = h.starting["domain"].as_str()?.to_owned();
        let baseline = a.lookup(p, h.starting)?;
        let mut scores: Scores = serde_json::from_value(baseline["scores"].clone()).ok()?;
        let growth = p.growth.as_ref()?;
        let table = &growth.modifiers;
        let initial = growth.offset(&scores)?;
        let mut offsets = BTreeMap::new();
        let branches = h
            .branch
            .iter()
            .map(|b| (h.owner.clone(), b.clone()))
            .collect::<Vec<_>>();
        let schedule = p
            .branches
            .as_ref()?
            .lookup(&[(h.owner.clone(), h.level)], &branches)?;
        let timeline = &schedule[&h.owner];
        let mut due = BTreeMap::new();
        for (key, at) in &self.scheduled {
            if at.track != h.owner || at.rank > h.level {
                continue;
            }
            if at.owner != at.track && h.branch.as_ref() != Some(&at.owner) {
                if timeline["pending"] == true {
                    return None;
                }
                continue;
            }
            if !timeline["occurrences"].as_array()?.iter().any(|row| {
                row["anchor"] == at.anchor
                    && row["owner"] == at.owner
                    && row["rank"] == at.rank
                    && row["title"] == at.label
            }) || due.insert(at.rank, key).is_some()
            {
                return None;
            }
        }
        let mut ledger = Vec::new();
        let mut choices: Vec<Selection> = Vec::new();
        let mut observations = Vec::new();
        let mut steps = h.steps.into_iter();
        let lookup = |choices: &[Selection], observations: &[(usize, Scores)]| {
            e.lookup(
                p,
                json!({"owner":h.owner,"level":h.level,"branch":h.branch,"background":background,
                "lineage":h.lineage,"chosen":choices,"observations":observations}),
            )
        };
        let mut reply = lookup(&choices, &observations)?;
        loop {
            let next = reply["next"]["id"]
                .get(1)
                .or_else(|| reply.get("pending_branch"))
                .and_then(Value::as_u64)
                .and_then(|v| usize::try_from(v).ok());
            while let Some((&rank, &key)) = due.first_key_value() {
                if next == Some(rank) {
                    return None;
                }
                if next.is_some_and(|r| rank > r) {
                    break;
                }
                let rule = self.rules.get(key)?;
                let delta = rule.fixed()?;
                scores = rule.grant(scores, &delta)?;
                if offsets.insert(rank, growth.offset(&scores)?).is_some() {
                    return None;
                }
                ledger.push(json!({"source":key,"rank":rank,"delta":delta,"scores":scores}));
                due.pop_first();
            }
            if let Some(rank) = next.filter(|_| reply.get("next").is_some()) {
                observations.push((rank, scores.clone()));
                reply = lookup(&choices, &observations)?;
            }
            let Some((selection, delta)) = steps.next() else {
                break;
            };
            if next != Some(selection.1) || reply["next"]["id"][0] != selection.0 {
                return None;
            }
            choices.push(selection.clone());
            // Verify before changing any score, even if the grant could meet its own prerequisite.
            reply = lookup(&choices, &observations)?;
            match (self.selected.get(&selection.2), delta) {
                (Some(key), Some(change)) => {
                    scores = self.rules.get(key)?.grant(scores, &change)?;
                    if offsets
                        .insert(selection.1, growth.offset(&scores)?)
                        .is_some()
                    {
                        return None;
                    }
                    ledger.push(json!({"source":selection.0,"rank":selection.1,"choice":selection.2,"delta":change,"scores":scores}));
                }
                (None, None) => (),
                _ => return None,
            }
        }
        if let Some(options) = pending_options(&mut reply) {
            for (id, option) in options {
                if let Some(key) = self.selected.get(id) {
                    let rule = self.rules.get(key)?;
                    option["allocation"] =
                        json!({"allowed":rule.allowed,"patterns":rule.patterns,"cap":rule.cap});
                }
            }
        }
        let mut modifiers = BTreeMap::new();
        for (axis, value) in &scores {
            modifiers.insert(axis, table.get(value.checked_sub(1)?)?);
        }
        let mut result =
            json!({"eligibility":reply,"changes":ledger,"scores":scores,"modifiers":modifiers});
        if let Some(gains) = h.gains {
            if !reply.get("complete")?.as_bool()? {
                return None;
            }
            result["growth"] = growth.history(&h.owner, h.level, initial, offsets, &gains)?;
        }
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspecting_pending_options_never_creates_a_decision() {
        for mut reply in [
            json!({"complete":true,"obtained":[]}),
            json!({"pending_branch":3}),
        ] {
            let before = reply.clone();
            assert!(pending_options(&mut reply).is_none());
            assert_eq!(reply, before);
        }
        let mut reply = json!({"next":{"allowed":{"a":{}}}});
        pending_options(&mut reply).unwrap().get_mut("a").unwrap()["allocation"] = json!(1);
        assert_eq!(reply["next"]["allowed"]["a"]["allocation"], 1);
    }

    fn values(a: usize, b: usize) -> Scores {
        BTreeMap::from([("lift".to_string(), a), ("range".to_string(), b)])
    }
    #[test]
    fn caps_belong_to_the_grant_and_never_lower_an_existing_value() {
        let rule = Rule {
            allowed: vec!["lift".into(), "range".into()],
            cap: 8,
            patterns: vec![vec![3, 3]],
        };
        let delta = rule.fixed().unwrap();
        assert_eq!(rule.grant(values(6, 11), &delta), Some(values(8, 11)));
        assert_eq!(rule.grant(values(1, 2), &delta), Some(values(4, 5)));
        assert_eq!(rule.grant(values(1, 2), &values(1, 5)), None);
    }
    #[test]
    fn preserve_distinct_patterns() {
        let rule = Rule {
            allowed: vec!["range".into(), "lift".into()],
            cap: 11,
            patterns: vec![vec![2, 3], vec![5]],
        };
        assert_eq!(rule.fixed(), None);
        assert_eq!(rule.grant(values(2, 3), &values(3, 2)), Some(values(5, 5)));
        assert_eq!(
            rule.grant(values(2, 3), &BTreeMap::from([("heat".to_string(), 5)])),
            None
        );
        assert_eq!(rule.grant(values(2, 3), &values(5, 0)), None);
    }
}
