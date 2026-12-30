//! Starting contributions from a selected owner and a fixed source.
//! These are baselines, before other grants or situational modifiers.
use super::{json, BTreeMap, BTreeSet, Deserialize, Digest, Progression, Sha256, Value};

#[path = "grants.rs"]
pub mod grants;

const PIN: &str = "ba0d2379e267f2e46a9df71ff6e82192f075adae0c690da09c94a62908a6e48f";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    progression: String,
    allocation: String,
    limit: usize,
    choices: BTreeMap<String, Choice>,
    fixed: BTreeMap<String, Vec<String>>,
    skills: BTreeMap<String, Skill>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Choice {
    source: String,
    allowed: Vec<String>,
    count: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Skill {
    label: String,
    axis: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    owner: String,
    domain: String,
    selected: Vec<String>,
    scores: BTreeMap<String, usize>,
}

impl Profile {
    pub fn admit(
        raw: &str,
        ranks: &Progression,
        rank_pin: &str,
        assignment: &super::scores::Assignment,
    ) -> Option<Self> {
        if format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN {
            return None;
        }
        let mut v: Value = serde_json::from_str(raw).ok()?;
        let p: Self = serde_json::from_value(v["ports"]["skills"].take()).ok()?;
        if p.progression != rank_pin
            || !assignment.matches(&p.allocation, p.fixed.keys())
            || !p.choices.keys().eq(ranks.tracks.keys())
        {
            return None;
        }
        p.check(&ranks.training.as_ref()?.axes)?;
        Some(p)
    }

    fn check(&self, axes: &[String]) -> Option<()> {
        let known = |keys: &[String]| {
            !keys.is_empty()
                && keys.windows(2).all(|pair| pair[0] < pair[1])
                && keys.iter().all(|k| self.skills.contains_key(k))
        };
        let mut labels = BTreeSet::new();
        let mut owners = BTreeSet::new();
        if self.limit != 1
            || self.choices.is_empty()
            || self.fixed.is_empty()
            || self.skills.iter().any(|(k, s)| {
                k.trim().is_empty()
                    || s.label.trim().is_empty()
                    || !labels.insert(&s.label)
                    || !axes.contains(&s.axis)
            })
            || self
                .fixed
                .iter()
                .any(|(k, v)| k.trim().is_empty() || !known(v) || !owners.insert(k))
            || self.choices.iter().any(|(k, c)| {
                k.trim().is_empty()
                    || c.source.trim().is_empty()
                    || !owners.insert(&c.source)
                    || c.count == 0
                    || c.count > c.allowed.len()
                    || !known(&c.allowed)
            })
        {
            return None;
        }
        Some(())
    }

    pub fn lookup(&self, ranks: &Progression, value: Value) -> Option<Value> {
        self.resolve(
            &ranks.training.as_ref()?.axes,
            &ranks.growth.as_ref()?.modifiers,
            ranks.levels.first()?.bonus,
            value,
        )
    }
    fn resolve(&self, axes: &[String], offsets: &[i32], bonus: i32, value: Value) -> Option<Value> {
        value.as_object()?;
        let input: Input = serde_json::from_value(value).ok()?;
        self.baseline(axes, offsets, bonus, input)
    }

    fn baseline(
        &self,
        axes: &[String],
        offsets: &[i32],
        bonus: i32,
        input: Input,
    ) -> Option<Value> {
        let offer = self.choices.get(&input.owner)?;
        let fixed = self.fixed.get(&input.domain)?;
        let selected: BTreeSet<_> = input.selected.iter().collect();
        if selected.len() != offer.count
            || selected.len() != input.selected.len()
            || selected
                .iter()
                .any(|key| offer.allowed.binary_search(key).is_err())
            || !input.scores.keys().eq(axes.iter())
        {
            return None;
        }
        let mut modifiers = BTreeMap::new();
        for (key, v) in input.scores {
            modifiers.insert(key, *offsets.get(v.checked_sub(1)?)?);
        }
        let mut rows = BTreeMap::new();
        for (k, s) in &self.skills {
            let mut sources = Vec::new();
            if fixed.binary_search(k).is_ok() {
                sources.push(&input.domain);
            }
            if selected.contains(k) {
                sources.push(&offer.source);
            }
            let base = *modifiers.get(&s.axis)?;
            let subtotal = if sources.is_empty() {
                base
            } else {
                base.checked_add(bonus)?
            };
            rows.insert(
                k,
                json!({"axis":s.axis,"label":s.label,"sources":sources,"value":subtotal}),
            );
        }
        Some(json!({"baseline":rows}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn crew() -> Profile {
        serde_json::from_value(json!({
            "progression":"revision","allocation":"first","limit":1,
            "choices":{"pilot":{"source":"academy","allowed":["aim","fly"],"count":1}},
            "fixed":{"navy":["fly"]},
            "skills":{"aim":{"label":"Aim","axis":"nerve"},"fly":{"label":"Fly","axis":"pace"}}
        }))
        .unwrap()
    }
    #[test]
    fn multiple_owners_share_one_contribution() {
        let p = crew();
        let axes = ["nerve".to_owned(), "pace".to_owned()];
        assert!(p.check(&axes).is_some());
        let ask = |v| p.resolve(&axes, &[-2, 0, 1], 4, v);
        let mut q = json!({"owner":"pilot","domain":"navy","selected":["fly"],"scores":{"nerve":1,"pace":3}});
        let result = ask(q.clone()).unwrap();
        assert_eq!(result["baseline"]["fly"]["value"], 5);
        assert_eq!(
            result["baseline"]["fly"]["sources"],
            json!(["navy", "academy"])
        );
        assert_eq!(result["baseline"]["aim"]["value"], -2);
        for v in [
            json!([]),
            json!(["unknown"]),
            json!(["fly", "fly"]),
            json!(["aim", "fly"]),
        ] {
            q["selected"] = v;
            assert!(ask(q.clone()).is_none());
        }
        q["selected"] = json!(["aim"]);
        assert_eq!(ask(q.clone()).unwrap()["baseline"]["aim"]["value"], 2);
        q["scores"]["pace"] = json!(0);
        assert!(ask(q).is_none());
    }
    #[test]
    fn ambiguous_or_incomplete_sources_fail_closed() {
        let mut p = crew();
        let axes = ["nerve".to_owned(), "pace".to_owned()];
        assert!(p.check(&[]).is_none());
        p.limit = 2;
        assert!(p.check(&axes).is_none());
        p.limit = 1;
        p.choices.get_mut("pilot").unwrap().source = "navy".to_owned();
        assert!(p.check(&axes).is_none());
    }
}
