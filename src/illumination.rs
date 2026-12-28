//! A point observation is stateless. The host samples each emitter independently.
//! Distance to an emitter and range of a sense are separate observations.
use crate::EvaluationError::{self, InvalidArtifact, InvalidRequest};
use serde_json::Value;

#[derive(Default)]
pub struct Field {
    magical: usize,
    ordinary: usize,
    pub darkness: bool,
}
pub struct Observation<'a> {
    pub ambient: &'static str,
    pub perceived: &'a str,
    pub gray: bool,
}
impl Field {
    pub fn add(&mut self, kind: &str, magical: bool) -> Result<(), EvaluationError> {
        let rank = match kind {
            "Bright Light" => 2,
            "Dim Light" => 1,
            _ => return Err(InvalidRequest),
        };
        let slot = if magical {
            &mut self.magical
        } else {
            &mut self.ordinary
        };
        *slot = (*slot).max(rank);
        Ok(())
    }
    pub fn observe<'a>(
        &self,
        vision: &'a Value,
        darkvision: bool,
        grayscale: bool,
    ) -> Result<Observation<'a>, EvaluationError> {
        let level = if self.darkness {
            self.magical
        } else {
            self.magical.max(self.ordinary)
        };
        let ambient = ["Darkness", "Dim Light", "Bright Light"][level];
        let adjusted = darkvision && !self.darkness && level < 2;
        let perceived = if adjusted {
            vision[ambient]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or(InvalidArtifact)?
        } else {
            ambient
        };
        Ok(Observation {
            ambient,
            perceived,
            gray: adjusted && level == 0 && grayscale,
        })
    }
}

#[test]
fn independent_bands_and_suppression() {
    let v = serde_json::json!({"Darkness":"Dim Light","Dim Light":"Bright Light"});
    let mut f = Field::default();
    assert!(f.observe(&v, true, true).unwrap().gray);
    f.add("Bright Light", false).unwrap();
    f.add("Dim Light", true).unwrap();
    f.darkness = true;
    assert_eq!(f.observe(&v, true, true).unwrap().perceived, "Dim Light");
    f.darkness = false;
    assert_eq!(f.observe(&v, false, true).unwrap().ambient, "Bright Light");
    assert!(f.add("unknown", true).is_err());
}

#[cfg(feature = "controls")]
mod admitted {
    use super::*;
    /// An admitted observer has no spell, item, casting cost or lifecycle of its own.
    pub struct Observer(Value);
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Source {
        source: String,
        kind: String,
        magical: bool,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Point {
        ambient: String,
        magical_darkness: bool,
        sources: Vec<Source>,
        sight: Value,
    }

    impl Observer {
        pub fn admit(raw: &str) -> Result<Self, EvaluationError> {
            if crate::hex_sha256(raw.as_bytes())
                != "7d7716dfc16c28c7ad52288adf6e29a39962019de6d97d7343ebe1dcfb42d34c"
            {
                return Err(InvalidArtifact);
            }
            Ok(Self(
                serde_json::from_str(raw).map_err(|_| InvalidArtifact)?,
            ))
        }

        pub fn sample(
            &self,
            factory: &crate::action_factory::SaveFactory,
            request: Value,
        ) -> Result<Value, EvaluationError> {
            let q: Point = serde_json::from_value(request).map_err(|_| InvalidRequest)?;
            let senses = factory.sight(&q.sight)?;
            let grants = senses["within_range"].as_object().ok_or(InvalidRequest)?;
            let dark = &self.0["darkvision"];
            let vision = &dark["light_perception"];
            let mut enhanced = false;
            let mut true_sight = false;
            for grant in grants.values() {
                if let Some(mapping) = grant.get("light_perception") {
                    if mapping != vision || grant["darkness_colors"] != dark["darkness_colors"] {
                        return Err(InvalidArtifact);
                    }
                    enhanced = true;
                }
                if let Some(kinds) = grant.get("see_in_darkness") {
                    let kind = if q.magical_darkness {
                        "magical"
                    } else {
                        "normal"
                    };
                    true_sight |= kinds
                        .as_array()
                        .ok_or(InvalidArtifact)?
                        .contains(&Value::from(kind));
                }
            }
            let mut field = Field {
                darkness: q.magical_darkness,
                ..Field::default()
            };
            if q.ambient != "Darkness" {
                field.add(&q.ambient, false)?;
            }
            let mut seen = std::collections::BTreeSet::new();
            for s in q.sources {
                if s.source.trim().is_empty() || !seen.insert(s.source) {
                    return Err(InvalidRequest);
                }
                field.add(&s.kind, s.magical)?;
            }
            let result = field.observe(
                vision,
                enhanced,
                dark["darkness_colors"] == "shades_of_gray",
            )?;
            let dim = self.0["obscures"]["illumination"] == result.perceived;
            let through_dark = true_sight && result.ambient == "Darkness";
            let penalty = (dim && !through_dark).then_some(&self.0["perception"]);
            Ok(serde_json::json!({
                "ambient":result.ambient,
                "perceived":if through_dark {"Sees through darkness"} else {result.perceived},
                "gray":result.gray && !through_dark, "perception":penalty,
                "senses":grants, "magical_darkness":field.darkness,
            }))
        }
    }
}
#[cfg(feature = "controls")]
pub use admitted::Observer;
