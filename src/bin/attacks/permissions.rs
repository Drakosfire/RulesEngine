//! Match a server-attested sheet occurrence against an immutable local release.
//! The caller rechecks revision, preparation, resources and encounter state.
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const PIN: &str = "268306a9986965d75452bc730059580685cf36e143da43d4aba2eb2c75e26e62";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Occurrence {
    action: String,
    caster: String,
    source: String,
    ability: String,
    level: u8,
    classes: BTreeMap<String, u8>,
    origin: Option<Origin>,
    progression: Option<Progression>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Progression {
    proficiency: u8,
    slots: BTreeMap<String, u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Origin {
    species: String,
    scores: BTreeMap<String, i32>,
    proficiency: i32,
    attack: i32,
    selected: Option<String>,
    sibling_actions: Vec<String>,
}

pub struct Permissions(BTreeMap<String, Vec<Value>>, Value);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    classes: BTreeMap<String, u8>,
    proficiency: u8,
    selected: Vec<String>,
}

pub fn selection(table: &Value, input: Value) -> Option<Value> {
    let facts: Selection = serde_json::from_value(input).ok()?;
    let hold = |reason: &str| Some(json!({"status":"hold","reason":reason}));
    if facts.classes.len() != 1 {
        return hold("class levels");
    }
    let (class, rank) = facts.classes.first_key_value()?;
    let row = &table[class];
    if row["rank"] != *rank || row["proficiency"] != facts.proficiency {
        return hold("class levels");
    }
    if row["limit"] != facts.selected.len() {
        return hold("incomplete choices");
    }
    let mut choices = BTreeMap::new();
    for key in facts.selected {
        let rule = &row["allowed"][&key];
        if !rule.is_object() || choices.insert(key, rule).is_some() {
            return hold("invalid choice");
        }
    }
    Some(json!({"status":"qualified","provider":row["source"],"choices":choices}))
}

impl Permissions {
    pub fn install(
        &mut self,
        raw: &str,
        read: impl Fn(&str) -> Option<String>,
    ) -> Option<(Value, Option<super::eligibility::Windows>)> {
        let hash = |s: &str| format!("{:x}", Sha256::digest(s.as_bytes()));
        // Each complete binding release pins its funding file.
        let manifest = hash(raw);
        if manifest != "11588529ca2c037db5d64da8b8a92f0da01ad51856d42bbfb3e5a5d1a81b8f63"
            && manifest != "5f5f8517f3a99541a3e0bb1773ab76b4ffecb2a1fafb4f97928a92044b7b2c0f"
            && manifest != "4efd8eeb424bbf79243857e524df1ba94cc0ab567c2f25c9291a1f78c0c46cee"
            && manifest != "59bafe3deaa0bedebd81be12ae04270de3dca8118beb7fc0e6fb9cfa0eb66670"
        {
            return None;
        }
        let data: Value = serde_json::from_str(raw).ok()?;
        for (key, pin) in data["pins"].as_object()? {
            if hash(&read(key)?) != *pin {
                return None;
            }
        }
        for (action, additions) in data["classes"].as_object()? {
            self.0
                .entry(action.clone())
                .or_default()
                .extend(additions.as_array()?.iter().cloned());
        }
        let windows = data
            .get("funded")
            .map(|v| serde_json::from_value(v.clone()))
            .transpose()
            .ok()?;
        Some((data["selection"].clone(), windows))
    }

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
        Some(Self(actions, data["mixed"].clone()))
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
        if !(1..=20).contains(&facts.level)
            || *rank == 0
            || facts.classes.values().map(|&n| u32::from(n)).sum::<u32>() != u32::from(facts.level)
        {
            return hold("class levels");
        }
        if let Some(progress) = facts.progression {
            let rule = &self.1;
            let other = rule["other"].as_str()?;
            let Some(second) = facts.classes.get(other) else {
                return hold("class combination");
            };
            if facts.classes.len() != 2
                || rule["caster"] != facts.caster
                || facts.origin.is_some()
                || !rule["ranks"].as_array()?.contains(&json!(second))
                || rule["proficiency"][facts.level.to_string()] != progress.proficiency
                || rule["slots"][rank.to_string()] != json!(progress.slots)
            {
                return hold("slot progression");
            }
        } else if facts.classes.len() != 1 {
            return hold("class levels");
        }
        if let Some(origin) = facts.origin {
            let mut matched = options
                .iter()
                .filter(|g| g["source"] == facts.source && g["species"] == origin.species);
            let Some(grant) = matched.next() else {
                return hold("origin");
            };
            if matched.next().is_some()
                || origin.sibling_actions.iter().any(|id| {
                    self.0.get(id).is_some_and(|rows| {
                        rows.iter().any(|row| {
                            row["provider"] == grant["provider"] && row["species"] == origin.species
                        })
                    })
                })
            {
                return hold("competing origin");
            }
            if !(2..=6).contains(&origin.proficiency) || !(-10..=30).contains(&origin.attack) {
                return hold("attack");
            }
            let mut choices = vec![];
            for ability in grant["abilities"].as_array()? {
                let key = ability.as_str()?.get(..3)?.to_ascii_lowercase();
                let Some(score) = origin.scores.get(&key) else {
                    return hold("score");
                };
                if !(1..=30).contains(score) {
                    return hold("score");
                }
                if (score - 10).div_euclid(2) + origin.proficiency == origin.attack {
                    choices.push(ability);
                }
            }
            if choices.is_empty() {
                return hold("ability");
            }
            let ability = match origin.selected {
                Some(a) => *choices.iter().find(|v| ***v == a)?,
                None if choices.len() == 1 => choices[0],
                None => {
                    return Some(
                        json!({"status":"choice","abilities":choices,"origin":grant["choice"]}),
                    )
                }
            };
            let mut bound = grant.clone();
            bound["ability"] = ability.clone();
            bound["caster"] = json!(facts.caster);
            return Some(json!({"status":"qualified","grant":bound,"class_level":rank}));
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
        if grant
            .get("rank")
            .is_some_and(|r| r != facts.level || r != *rank)
        {
            return hold("class levels");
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
    #[test]
    fn scoped_selection() {
        let t = json!({"x":{"source":"z","rank":1,"proficiency":2,"limit":2,"allowed":{"a":{},"b":{}}}});
        let q = json!({"classes":{"x":1},"selected":["a","b"],"proficiency":2});
        assert_eq!(selection(&t, q.clone()).unwrap()["provider"], "z");
        for (key, value) in [
            ("proficiency", json!(8)),
            ("selected", json!(["a"])),
            ("selected", json!(["a", "a"])),
            ("selected", json!(["a", "c"])),
            ("classes", json!({"x":2})),
            ("classes", json!({"x":1,"y":1})),
        ] {
            let mut v = q.clone();
            v[key] = value;
            assert_eq!(selection(&t, v).unwrap()["status"], "hold")
        }
        let (mut p, mut q) = sample();
        p.0.get_mut("a").unwrap()[0]["rank"] = json!(1);
        assert_eq!(p.check(q.clone()).unwrap()["status"], "hold");
        q["classes"]["opaque"] = json!(1);
        q["level"] = json!(1);
        assert_eq!(p.check(q).unwrap()["status"], "qualified");
        assert!(p.install("{}", |_| None).is_none());
    }
    fn sample() -> (Permissions, Value) {
        let option = json!({"caster":"opaque","source":"Test","ability":"Charisma"});
        (
            Permissions(BTreeMap::from([("a".into(), vec![option])]), Value::Null),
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

    #[test]
    fn origin_uses_printed_attack_not_class_header() {
        let (mut p, mut q) = sample();
        p.0.get_mut("a").unwrap().push(json!({"species":"test","choice":"Blue","source":"Other","provider":"origin","abilities":["Wisdom","Charisma"]}));
        q["source"] = json!("Other");
        q["origin"] = json!({"species":"test","attack":5,"proficiency":3,"scores":{"wis":14,"cha":8},"sibling_actions":[]});
        assert_eq!(p.check(q.clone()).unwrap()["grant"]["ability"], "Wisdom");
        q["origin"]["scores"]["cha"] = json!(15);
        assert_eq!(p.check(q.clone()).unwrap()["status"], "choice");
        q["origin"]["selected"] = json!("Charisma");
        assert_eq!(p.check(q.clone()).unwrap()["grant"]["ability"], "Charisma");
        q["origin"]["sibling_actions"] = json!(["a"]);
        assert_eq!(p.check(q).unwrap()["status"], "hold");
    }

    #[test]
    fn mixed_rank_uses_two_bases() {
        let (mut p, mut q) = sample();
        p.1 = json!({"caster":"opaque","other":"extra","ranks":[1,2],"slots":{"4":{"1":4,"2":3}},"proficiency":{"6":3}});
        q["classes"] = json!({"extra":2,"opaque":4});
        q["progression"] = json!({"proficiency":3,"slots":{"1":4,"2":3}});
        assert_eq!(p.check(q.clone()).unwrap()["class_level"], 4);
        for (key, value) in [
            ("level", json!(5)),
            ("classes", json!({"other":2,"opaque":4})),
            (
                "progression",
                json!({"proficiency":2,"slots":{"1":4,"2":3}}),
            ),
            (
                "progression",
                json!({"proficiency":3,"slots":{"1":4,"2":3,"3":3}}),
            ),
        ] {
            let mut bad = q.clone();
            bad[key] = value;
            assert_eq!(p.check(bad).unwrap()["status"], "hold");
        }
    }
}
