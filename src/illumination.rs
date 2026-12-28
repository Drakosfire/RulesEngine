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
