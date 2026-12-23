//! Save and cast triggers are separate from a settled transition to death.
use super::{Cast, EvaluationError, InvalidArtifact, Program, Save};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Trigger {
    Cast,
    Failure,
    Success,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Rule {
    when: Trigger,
    kind: String,
    feet: u32,
}

fn emit(rules: &[Rule], saves: &[Save]) -> Result<Vec<Value>, EvaluationError> {
    let mut result = Vec::new();
    for rule in rules {
        if !(1..=99999).contains(&rule.feet) {
            return Err(InvalidArtifact);
        }
        match (&rule.when, rule.kind.as_str()) {
            (Trigger::Cast, "audible" | "push_unsecured_inside_away") => {
                result.push(json!({"kind":rule.kind,"feet":rule.feet}));
            }
            (Trigger::Success | Trigger::Failure, "push_away") => {
                for save in saves {
                    if save.success == matches!(rule.when, Trigger::Success) {
                        result
                            .push(json!({"kind":rule.kind,"target":save.target,"feet":rule.feet}));
                    }
                }
            }
            _ => return Err(InvalidArtifact),
        }
    }
    Ok(result)
}
#[derive(Deserialize, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum DeathMarker {
    FrozenStatue { until: Boundary },
}
#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Boundary {
    Thawed,
}

impl Program {
    // The multi-target evaluator holds every recipient starting at zero HP.
    // Bind markers to this event only, after all life decisions settle.
    pub(crate) fn death_markers(
        &self,
        cast: &Cast,
        outcome: &Value,
    ) -> Result<Option<Value>, EvaluationError> {
        let Some(term) = &self.step.on_death else {
            return Ok(None);
        };
        if outcome["settled"] != true {
            return Err(InvalidArtifact);
        }
        let mut markers = serde_json::Map::new();
        for id in &cast.targets {
            let life = &outcome["life"][id];
            if life["dead"].as_bool().ok_or(InvalidArtifact)? {
                let allocation = &outcome["allocation"]["targets"][id];
                if allocation["taken"].as_u64().ok_or(InvalidArtifact)? == 0
                    || !allocation["dropped"].as_bool().ok_or(InvalidArtifact)?
                {
                    return Err(InvalidArtifact);
                }
                markers.insert(id.clone(), json!(term));
            }
        }
        Ok(Some(Value::Object(markers)))
    }

    pub(crate) fn consequences(&self, cast: &Cast) -> Result<Vec<Value>, EvaluationError> {
        emit(&self.step.consequences, &cast.saves)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn movement_is_per_save_and_sound_is_once() {
        let mut rules:Vec<Rule>=serde_json::from_value(json!([{"when":"failure","kind":"push_away","feet":5},{"when":"cast","kind":"audible","feet":90}])).unwrap();
        let mut saves = [
            Save {
                target: "a".into(),
                success: false,
            },
            Save {
                target: "b".into(),
                success: true,
            },
        ];
        let result = emit(&rules, &saves).unwrap();
        assert_eq!(result.len(), 2);
        assert_eq!(result[0]["target"], "a");
        assert_eq!(result[1]["feet"], 90);
        saves[0].success = true;
        assert_eq!(emit(&rules, &saves).unwrap(), &result[1..]);
        rules[0].when = Trigger::Success;
        assert_eq!(emit(&rules, &saves).unwrap().len(), 3);
        rules[0].when = Trigger::Cast;
        assert!(emit(&rules, &saves).is_err());
    }
}
