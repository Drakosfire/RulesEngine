//! Discovery and settlement use the same closed source windows.
//! The authenticated host supplies the revision's ranks and origin.
use super::progression::Progression;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields, untagged)]
enum Grant {
    Local {
        pool: String,
        track: String,
        start: u32,
        before: u32,
    },
    Origin {
        pool: String,
        origin: String,
    },
}
#[derive(Deserialize)]
#[serde(transparent)]
pub struct Windows(BTreeMap<String, Grant>);

impl Windows {
    pub fn lookup(&self, progression: &Progression, context: Value) -> Option<Value> {
        let (derived, available) = self.matching(progression, context)?;
        Some(json!({"qualified":available,"total":derived["total"]}))
    }

    pub fn authorize(
        &self,
        progression: &Progression,
        context: Value,
        requested: &Value,
    ) -> Option<Value> {
        let (derived, available) = self.matching(progression, context)?;
        let selected = requested.as_array()?;
        for s in selected {
            let id = s.as_str()?;
            // Existing first-rank grant and selection checks still apply.
            if (derived["total"] != 1 || self.0.contains_key(id)) && !available.contains_key(id) {
                return None;
            }
        }
        Some(derived)
    }

    fn matching(
        &self,
        progression: &Progression,
        mut context: Value,
    ) -> Option<(Value, BTreeMap<String, String>)> {
        let origin = context.as_object_mut()?.remove("origin")?;
        let derived = progression.quantities(context)?;
        let available = self.select(&derived, origin.as_str()?)?;
        Some((derived, available))
    }

    fn select(&self, derived: &Value, identity: &str) -> Option<BTreeMap<String, String>> {
        let mut found = BTreeMap::new();
        for (id, grant) in &self.0 {
            match grant {
                Grant::Local {
                    pool,
                    track,
                    start,
                    before,
                } => {
                    let limit = &derived["limits"][pool];
                    if limit.is_null() {
                        continue;
                    }
                    if limit["owner"] != *track {
                        return None;
                    }
                    let rank = u32::try_from(limit["rank"].as_u64()?).ok()?;
                    if (*start..*before).contains(&rank) {
                        found.insert(id.clone(), pool.clone());
                    }
                }
                Grant::Origin { origin, pool } => {
                    if !origin.is_empty() && identity.trim().eq_ignore_ascii_case(origin) {
                        found.insert(id.clone(), pool.clone());
                    }
                }
            }
        }
        Some(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unrelated_local_and_origin_sources() {
        let w:Windows=serde_json::from_value(json!({"repair":{"pool":"fuel","track":"pilot","start":2,"before":6},"jump":{"origin":"Lunar","pool":"charge"}})).unwrap();
        let mut d = json!({"total":9,"limits":{"fuel":{"owner":"pilot","rank":2}}});
        assert_eq!(w.select(&d, " lunar ").unwrap().len(), 2);
        d["limits"]["fuel"]["rank"] = json!(6);
        assert!(w.select(&d, "Lunar citizen").unwrap().is_empty());
        d["limits"]["fuel"]["owner"] = json!("other");
        assert!(w.select(&d, "Lunar").is_none());
    }
}
