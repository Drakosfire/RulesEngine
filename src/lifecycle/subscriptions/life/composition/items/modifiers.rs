//! Conditional terms are data on a reviewed item, never supplied by the actor.
use super::*;

fn label(k: &str) -> bool {
    !k.is_empty() && k.trim() == k && k.len() <= 256
}

pub(super) fn validate(data: &Value) -> Result<()> {
    for (owner, p) in data["programs"].as_object().ok_or(InvalidArtifact)? {
        let item = &p["ports"]["item"];
        let Some(terms) = item.get("modifiers") else {
            check(data["bindings"][owner].get("modifier_review").is_none())?;
            continue;
        };
        let req = terms["requirements"].as_object().ok_or(InvalidArtifact)?;
        let add = terms["add"].as_object().ok_or(InvalidArtifact)?;
        let binding = &data["bindings"][owner];
        check(
            label(owner)
                && binding["program"] == *owner
                && binding.get("weapon").is_none()
                && binding["modifier_review"] == hash(&json!([owner, p, data["proof"][owner]]))
                && data["proof"][owner]
                    .as_str()
                    .is_some_and(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
                && terms.as_object().is_some_and(|v| v.len() == 3)
                && terms["attuned"] == true
                && !req.is_empty()
                && req.iter().all(|(k, v)| label(k) && v.is_boolean())
                && !add.is_empty()
                && add.iter().all(|(k, v)| {
                    label(k)
                        && v.as_i64()
                            .is_some_and(|n| n != 0 && n.unsigned_abs() < 65536)
                }),
        )?;
    }
    Ok(())
}

impl Factory {
    pub fn modifier_terms(&self, source: &str) -> Option<(&Value, &str)> {
        let entry = &self.0["bindings"][source];
        if entry["program"] != source {
            return None;
        }
        Some((
            self.0["programs"][source]["ports"]["item"].get("modifiers")?,
            self.0["proof"][source].as_str()?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn artifact() -> Value {
        let p = json!({"schema":"h4.action/1","held":[],"ports":{"item":{"modifiers":{"requirements":{"open":false},"attuned":true,"add":{"balance":-2}}}}});
        let proof = "f".repeat(64);
        let review = hash(&json!(["anchor", p, proof]));
        json!({"bindings":{"anchor":{"program":"anchor","modifier_review":review}},"programs":{"anchor":p},"proof":{"anchor":proof}})
    }
    #[test]
    fn reviewed_item_loses_no_guards() {
        let a = artifact();
        let reader = Factory::admit(&a.to_string()).unwrap();
        assert_eq!(
            reader.modifier_terms("anchor").unwrap().0["add"]["balance"],
            -2
        );
        assert!(reader.modifier_terms("unknown").is_none());
        for path in [
            "/programs/anchor/ports/item/modifiers/requirements/open",
            "/programs/anchor/ports/item/modifiers/add/balance",
            "/bindings/anchor/modifier_review",
            "/proof/anchor",
        ] {
            let mut b = a.clone();
            *b.pointer_mut(path).unwrap() = json!(true);
            assert!(Factory::admit(&b.to_string()).is_err());
        }
        let mut b = a.clone();
        b["programs"]["anchor"]["ports"]["item"] = json!({});
        assert!(Factory::admit(&b.to_string()).is_err());
    }
}
