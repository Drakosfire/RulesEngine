//! Timed conditions use the same grant, payment and roll policy as other saves.
use super::*;

pub(super) fn quote_condition(
    spec: &Value,
    level: Value,
    payment: Value,
) -> Result<Value, EvaluationError> {
    if spec["target"] != "simultaneous"
        || spec["range"] != "Self"
        || payment.is_null()
        || spec.get("damage").is_some()
        || number(&spec["cone_feet"])? == 0
        || spec["on_failure"]["until"] != "end_caster_next_turn"
    {
        return Err(InvalidArtifact);
    }
    Ok(
        json!({"status":"quoted","shape":"cone","extent":spec["cone_feet"],
        "ability":text(&spec["ability"])?.to_lowercase(),"level":level,"payment":payment,
        "on_failure":spec["on_failure"],"program":spec["program"]}),
    )
}

impl SaveFactory {
    pub fn recipient_term(&self, program: &Value) -> Result<&Value, EvaluationError> {
        self.0.body["decision"]["routes"].as_array().ok_or(InvalidArtifact)?.iter().map(|r|&r["steps"][0]).find(|s|s["op"]=="recurring_save" && s["program"]==*program && s["retry"]==json!({"owner":"recipient","event":"turn_end","occurrence":"each","success":"target","failure":"retain"})).ok_or(InvalidRequest)
    }

    /// The host binds active, unexpired programs to recipients in the reviewed
    /// snapshot. Only admitted terms can add roll modes. Composition still owns
    /// cancellation, and concentration rolls never receive these attack flags.
    pub fn apply_attack_conditions(
        &self,
        trial: &mut Value,
        from_attack: impl Fn(&Value) -> Option<Value>,
    ) -> Result<(), EvaluationError> {
        let Some(active) = trial["snapshot"]["review"].get("condition_sources") else {
            return Ok(());
        };
        let mut incoming = BTreeSet::new();
        let mut outgoing = BTreeSet::new();
        for (actor, programs) in active.as_object().ok_or(InvalidRequest)? {
            if trial["snapshot"]["interaction"]["base"]["actors"]
                .get(actor)
                .is_none()
            {
                return Err(InvalidRequest);
            }
            for program in programs.as_array().ok_or(InvalidRequest)? {
                let term = self.0.body["decision"]["routes"]
                    .as_array()
                    .ok_or(InvalidArtifact)?
                    .iter()
                    .map(|r| &r["steps"][0])
                    .find(|s| {
                        (s["op"] == "save_condition" || s["op"] == "recurring_save")
                            && s["program"] == *program
                    })
                    .map(|step| step["on_failure"].clone())
                    .or_else(|| from_attack(program))
                    .ok_or(InvalidRequest)?;
                for mode in term["attack_roll_modifiers"]
                    .as_array()
                    .ok_or(InvalidArtifact)?
                {
                    match mode.as_str() {
                        Some("incoming_advantage") => incoming.insert(actor.clone()),
                        Some("outgoing_disadvantage") => outgoing.insert(actor.clone()),
                        _ => return Err(InvalidArtifact),
                    };
                }
            }
        }
        let impaired = outgoing.contains(text(&trial["snapshot"]["review"]["actor"])?);
        for (target, flags) in trial["eligible"].as_object_mut().ok_or(InvalidRequest)? {
            for (key, extra) in [
                ("advantage", incoming.contains(target)),
                ("disadvantage", impaired),
            ] {
                let given = flags[key].as_bool().ok_or(InvalidRequest)?;
                flags[key] = json!(given || extra);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn condition_quote_carries_no_damage_and_requires_payment() {
        let spec = json!({"target":"simultaneous","range":"Self","op":"save_condition",
            "cone_feet":30,"ability":"Wisdom","price":1,"level":2,"turn_limit":1,
            "program":"synthetic","on_failure":{"until":"end_caster_next_turn"}});
        let mut input = json!({"turn_spends":0,"caps":{"1":1,"2":1,"3":1},"remaining":{"1":1,"2":0,"3":1},"dc":14});
        assert_eq!(
            save_quote(&spec, &input).unwrap()["decision"]["options"],
            json!([3])
        );
        input["slot"] = json!(3);
        let output = save_quote(&spec, &input).unwrap();
        assert_eq!(output["ability"], "wisdom");
        assert_eq!(output["extent"], 30);
        assert_eq!(output["payment"]["remaining"], 0);
        assert!(output.get("count").is_none());
        input["slot"] = json!(2);
        assert!(save_quote(&spec, &input).is_err());
    }
    #[test]
    fn modes_are_additive_per_target_and_unknown_programs_reject() {
        let factory = SaveFactory(ValidatedRule {
            artifact_digest: String::new(),
            body: json!({"decision":{"routes":[{"steps":[{
                "op":"save_condition","program":"a","on_failure":{"attack_roll_modifiers":["incoming_advantage","outgoing_disadvantage"]}
            }]}]}}),
        });
        let mut trial = json!({"snapshot":{"review":{"actor":"one","condition_sources":{"one":["a","a"],"two":["a"]}},
            "interaction":{"base":{"actors":{"one":{},"two":{},"three":{}}}}},
            "eligible":{"two":{"advantage":false,"disadvantage":false},"three":{"advantage":false,"disadvantage":false}}});
        factory
            .apply_attack_conditions(&mut trial, |_| None)
            .unwrap();
        assert_eq!(
            trial["eligible"]["two"],
            json!({"advantage":true,"disadvantage":true})
        );
        assert_eq!(
            trial["eligible"]["three"],
            json!({"advantage":false,"disadvantage":true})
        );
        trial["snapshot"]["review"]["condition_sources"]["two"] = json!(["foreign"]);
        assert!(factory
            .apply_attack_conditions(&mut trial, |_| None)
            .is_err());
    }
}

#[cfg(test)]
mod recipient_tests {
    use super::*;

    #[test]
    fn only_recipient_owned_repeat_terms_are_admitted() {
        let spec = json!({"program":"p","op":"recurring_save","level":2,"price":1,
            "base_targets":1,"extra_targets_per_slot":1,"turn_limit":1,
            "retry":{"event":"turn_end","owner":"recipient","occurrence":"each","failure":"retain","success":"target"}});
        let mut factory = SaveFactory(ValidatedRule {
            artifact_digest: String::new(),
            body: json!({"decision":{"routes":[{"id":"x","steps":[spec]}]}}),
        });
        let input =
            json!({"action":"x","slot":4,"caps":{"4":2},"remaining":{"4":2},"turn_spends":0});
        let result = factory.quote(&input).unwrap();
        assert_eq!(result["count"], 3);
        assert_eq!(result["payment"]["remaining"], 1);
        assert!(factory.recipient_term(&json!("p")).is_ok());
        assert!(factory.recipient_term(&json!("other")).is_err());
        factory.0.body["decision"]["routes"][0]["steps"][0]["retry"]["success"] = json!("cast");
        assert!(factory.recipient_term(&json!("p")).is_err());
    }
}
