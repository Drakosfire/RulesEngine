//! Immutable progression coordinates. These confer no ownership or permission.
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const PIN: &str = "31703a00ee6a583bc355907eaaf820756daa630f70428d9722ad49fffd069ef5";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {
    threshold: u64,
    bonus: i32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Track {
    table: String,
    rows: Vec<BTreeMap<String, Option<String>>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Progression {
    aggregate: String,
    levels: Vec<Level>,
    tracks: BTreeMap<String, Track>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, untagged)]
enum Request {
    Points {
        points: u64,
    },
    Ranks {
        ranks: Vec<(String, usize)>,
        total: usize,
    },
}

impl Progression {
    pub fn admit(raw: &str) -> Option<Self> {
        if format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN {
            return None;
        }
        let mut program: Value = serde_json::from_str(raw).ok()?;
        if program["schema"] != "h4.action/1"
            || program["held"] != json!([])
            || program["ports"].as_object()?.len() != 1
        {
            return None;
        }
        Self::parse(program["ports"]["progression"].take())
    }

    fn parse(body: Value) -> Option<Self> {
        let profile: Self = serde_json::from_value(body).ok()?;
        if profile.aggregate != "sum"
            || profile.levels.first()?.threshold != 0
            || profile
                .levels
                .windows(2)
                .any(|w| w[0].threshold >= w[1].threshold)
            || profile.tracks.is_empty()
            || profile.tracks.iter().any(|(k, t)| {
                k.is_empty() || t.table.is_empty() || t.rows.len() != profile.levels.len()
            })
        {
            return None;
        }
        Some(profile)
    }

    pub fn lookup(&self, input: Value) -> Option<Value> {
        let query: Request = serde_json::from_value(input).ok()?;
        let mut local = BTreeMap::new();
        let total = match query {
            Request::Points { points } => {
                self.levels.partition_point(|row| row.threshold <= points)
            }
            Request::Ranks { ranks, total } => {
                if total == 0 || total > self.levels.len() || ranks.len() > self.tracks.len() {
                    return None;
                }
                let mut sum = 0usize;
                for (key, rank) in ranks {
                    sum = sum.checked_add(rank)?;
                    let row = self.tracks.get(&key)?.rows.get(rank.checked_sub(1)?)?;
                    if local.insert(key, row).is_some() {
                        return None;
                    }
                }
                if sum != total {
                    return None;
                }
                total
            }
        };
        let row = self.levels.get(total.checked_sub(1)?)?;
        Some(json!({"total":total,"threshold":row.threshold,"bonus":row.bonus,"tracks":local}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Value {
        json!({"aggregate":"sum","levels":[{"threshold":0,"bonus":1},{"threshold":7,"bonus":4},{"threshold":10,"bonus":6}],
      "tracks":{"alpha":{"table":"A","rows":[{"p":null},{"p":"x"},{"p":"z"}]},"beta":{"table":"B","rows":[{"q":"1"},{"q":"3"},{"q":"7"}]}}})
    }
    #[test]
    fn split_and_total() {
        let p = Progression::parse(example()).unwrap();
        let request = json!({"ranks":[["alpha",1],["beta",2]],"total":3});
        let result = p.lookup(request.clone()).unwrap();
        assert_eq!(
            result,
            json!({"total":3,"threshold":10,"bonus":6,"tracks":{"alpha":{"p":null},"beta":{"q":"3"}}})
        );
        assert_eq!(
            p.lookup(json!({"ranks":[["beta",2],["alpha",1]],"total":3}))
                .unwrap(),
            result
        );
        for (points, total) in [(0, 1), (6, 1), (7, 2), (9, 2), (10, 3), (100, 3)] {
            let answer = p.lookup(json!({"points":points})).unwrap();
            assert_eq!(answer["total"], total);
            assert_eq!(answer["tracks"], json!({}));
        }
        assert_eq!(p.lookup(request).unwrap(), result);
    }
    #[test]
    fn no_guessing() {
        let p = Progression::parse(example()).unwrap();
        for bad in [
            json!({"points":1,"total":1,"ranks":[["alpha",1]]}),
            json!({"points":-1}),
            json!({"points":2.1}),
            json!({"points":0,"grant":true}),
            json!({"ranks":[],"total":0}),
        ] {
            assert!(p.lookup(bad).is_none());
        }
        for ranks in [
            json!([["beta", 1], ["beta", 1]]),
            json!([["a", 2]]),
            json!([["alpha", 1]]),
            json!([["alpha", 0], ["beta", 2]]),
            json!([["alpha", true]]),
        ] {
            assert!(p.lookup(json!({"ranks":ranks,"total":2})).is_none());
        }
        let mut config = example();
        config["levels"][2]["threshold"] = json!(7);
        assert!(Progression::parse(config).is_none());
        assert!(Progression::admit(&example().to_string()).is_none());
    }
}
