//! Match a server-attested sheet occurrence against an immutable local release.
//! The caller rechecks revision, preparation, resources and encounter state.
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const PIN: &str = "93c1c9101106f07fba266902aab931b07d11223ef70b5ee460a9d8007a976d83";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Occurrence {
    action: String,
    caster: String,
    source: String,
    ability: String,
    level: u8,
    classes: BTreeMap<String, u8>,
}

pub struct Permissions(BTreeMap<String, Vec<Value>>);

impl Permissions {
    pub fn admit(raw: &str, attacks: &str, saves: &str) -> Option<Self> {
        let hash = |s: &str| format!("{:x}", Sha256::digest(s.as_bytes()));
        if hash(raw) != PIN {
            return None;
        }
        let data: Value = serde_json::from_str(raw).ok()?;
        let mut actions: BTreeMap<String, Vec<Value>> =
            serde_json::from_value(data["actions"].clone()).ok()?;
        for (name, content) in [("catalog", attacks), ("saves", saves)] {
            if data["catalogs"][name] != hash(content) {
                return None;
            }
            let catalog: Value = serde_json::from_str(content).ok()?;
            for family in ["rows", "recovery", "temporary", "timed"] {
                if let Some(rows) = catalog[family].as_array() {
                    for row in rows {
                        actions
                            .get_mut(row["action"].as_str()?)?
                            .extend(row["grants"].as_array()?.iter().cloned());
                    }
                }
            }
        }
        Some(Self(actions))
    }

    pub fn check(&self, input: Value) -> Option<Value> {
        let facts: Occurrence = serde_json::from_value(input).ok()?;
        let hold = |reason: &str| Some(json!({"status":"hold","reason":reason}));
        let Some(options) = self.0.get(&facts.action) else {
            return hold("inspection");
        };
        let Some(rank) = facts.classes.get(&facts.caster) else {
            return hold("class");
        };
        if !(1..=20).contains(&facts.level) || facts.classes.len() != 1 || *rank != facts.level {
            return hold("class levels");
        }
        let mut matches = options
            .iter()
            .filter(|g| g["caster"] == facts.caster && g["source"] == facts.source);
        let Some(grant) = matches.next() else {
            return hold("source");
        };
        if matches.next().is_some() {
            return hold("ambiguous source");
        }
        if !grant["ability"]
            .as_str()?
            .get(..3)?
            .eq_ignore_ascii_case(&facts.ability)
        {
            return hold("ability");
        }
        Some(json!({"status":"qualified","grant":grant,"class_level":rank}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> (Permissions, Value) {
        let option = json!({"caster":"opaque","source":"Test","ability":"Charisma"});
        (
            Permissions(BTreeMap::from([("a".into(), vec![option])])),
            json!({"action":"a","source":"Test","caster":"opaque","ability":"CHA","classes":{"opaque":6},"level":6}),
        )
    }
    #[test]
    fn qualify_exact_source() {
        let (mut p, q) = sample();
        assert_eq!(p.check(q.clone()).unwrap()["class_level"], 6);
        for (key, value) in [
            ("ability", json!("int")),
            ("source", json!("other")),
            ("level", json!(7)),
            ("classes", json!({"opaque":5,"other":1})),
            ("caster", json!("other")),
            ("action", json!("absent")),
        ] {
            let mut wrong = q.clone();
            wrong[key] = value;
            assert_eq!(p.check(wrong).unwrap()["status"], "hold");
        }
        let options = p.0.get_mut("a").unwrap();
        options.push(options[0].clone());
        assert_eq!(p.check(q).unwrap()["reason"], "ambiguous source");
        assert!(Permissions::admit("{}", "", "").is_none());
    }
}
