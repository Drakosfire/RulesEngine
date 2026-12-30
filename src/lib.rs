//! H4 offline. Extend the exact artifact admission pattern of RLH-11 (5336588).
//! Only the caller reads bytes. No mutation, graph access, inference or clock.
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
pub mod illumination;
mod operations;
use operations::{apply, typed};

const APPROVED: &str = "dd36bc868543b29c4ae2bb6abe82296602f0c49ece75398d285c805755314b29";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EvaluationError {
    InvalidArtifact,
    WrongRuleset,
    InvalidRequest,
}
use EvaluationError::*;

#[derive(Debug, Clone)]
pub struct ValidatedRule {
    artifact_digest: String,
    body: Value,
}

fn hex_sha256(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn parsed_and_verified(text: &str, pins: &[&str]) -> Result<ValidatedRule, EvaluationError> {
    if text.len() > 1024 * 1024 {
        return Err(InvalidArtifact);
    }
    let mut value: Value = serde_json::from_str(text).map_err(|_| InvalidArtifact)?;
    // Canonical input also rejects duplicate fields and ambiguous encodings.
    if serde_json::to_string(&value).map_err(|_| InvalidArtifact)? != text.trim() {
        return Err(InvalidArtifact);
    }
    let supplied = value
        .as_object_mut()
        .and_then(|o| o.remove("canonical_sha256"))
        .and_then(|d| d.as_str().map(str::to_owned))
        .ok_or(InvalidArtifact)?;
    let bytes = serde_json::to_vec(&value).map_err(|_| InvalidArtifact)?;
    if supplied != hex_sha256(&bytes)
        || !pins.contains(&supplied.as_str())
        || value["schema_version"] != "rules_formal_artifact_v2"
        || value["review"]["disposition"] != "approved"
    {
        return Err(InvalidArtifact);
    }
    let routes = value["decision"]["routes"]
        .as_array()
        .ok_or(InvalidArtifact)?;
    let units = value["evidence"]["units"]
        .as_object()
        .ok_or(InvalidArtifact)?;
    if routes.is_empty()
        || routes.len()
            > (if supplied == include_str!("derived.pin").trim() {
                36
            } else if supplied == include_str!("recipient.pin").trim() {
                34
            } else {
                32
            })
        || units.is_empty()
    {
        return Err(InvalidArtifact);
    }
    for route in routes {
        let steps = route["steps"].as_array().ok_or(InvalidArtifact)?;
        let proof = route["proof"].as_object().ok_or(InvalidArtifact)?;
        if steps.len() > 128 || (route["hold"].is_null() && (steps.is_empty() || proof.is_empty()))
        {
            return Err(InvalidArtifact);
        }
        for group in proof.values() {
            let ids = group.as_array().ok_or(InvalidArtifact)?;
            if ids.is_empty()
                || ids
                    .iter()
                    .any(|v| v.as_str().is_none_or(|s| !units.contains_key(s)))
            {
                return Err(InvalidArtifact);
            }
        }
    }
    Ok(ValidatedRule {
        artifact_digest: supplied,
        body: value,
    })
}

pub fn validate_artifact(text: &str) -> Result<ValidatedRule, EvaluationError> {
    parsed_and_verified(text, &[APPROVED])
}

#[cfg(feature = "controls")]
pub fn validate_control(text: &str) -> Result<ValidatedRule, EvaluationError> {
    parsed_and_verified(text, &include!("controls.in"))
}

fn operand(
    v: &Value,
    route: &Value,
    facts: &Value,
    reads: &Value,
    out: &Map<String, Value>,
) -> Option<Value> {
    let Some(token) = v.as_str() else {
        return Some(v.clone());
    };
    if let Some(k) = token.strip_prefix('@') {
        let val = facts.get(k)?;
        return typed(reads.get(k)?.as_str()?, val).then(|| val.clone());
    }
    if let Some(k) = token.strip_prefix('%') {
        return out.get(k).cloned();
    }
    if let Some(k) = token.strip_prefix('$') {
        return route["values"].get(k).cloned();
    }
    Some(v.clone())
}

fn route_result(route: &Value, facts: &Value, reads: &Value) -> Value {
    let mut trace = Map::new();
    let mut status = "ready";
    let mut reason = Value::Null;
    if let Some(hold) = route["hold"].as_str() {
        status = "unresolved";
        reason = json!(hold);
    } else {
        for step in route["steps"].as_array().expect("validated") {
            let Some([Value::String(name), Value::String(op), args @ ..]) =
                step.as_array().map(Vec::as_slice)
            else {
                status = "unresolved";
                reason = json!("malformed instruction");
                break;
            };
            let values: Option<Vec<_>> = args
                .iter()
                .map(|x| operand(x, route, facts, reads, &trace))
                .collect();
            let Some(result) = values.and_then(|v| apply(op, &v)) else {
                status = "unresolved";
                reason = json!({"step":name,"operands":args});
                break;
            };
            trace.insert(name.clone(), result.clone());
            if result == false {
                status = match name.as_str() {
                    "within_profile" | "consistent" => "unresolved",
                    "access" => "ineligible",
                    "available" => "exhausted",
                    _ => continue,
                };
                reason = json!(name);
                break;
            }
        }
    }
    let mut result = json!({"grant":route["id"],"status":status,"reason":reason,"trace":trace,"proof":route["proof"],
        "instructions":route["steps"],"fields":route["values"],"edges":route["edges"],"requirements":route["checks"]});
    if status == "ready" {
        if !["consistent", "within_profile", "access", "available"]
            .iter()
            .all(|k| trace.get(*k) == Some(&Value::Bool(true)))
            || !trace.get("casting").is_some_and(Value::is_string)
            || !trace.get("save_ability").is_some_and(Value::is_string)
            || !trace.get("dc").is_some_and(Value::is_i64)
            || !trace.get("encounter").is_some_and(Value::is_boolean)
        {
            result["status"] = json!("unresolved");
            result["reason"] = json!("missing output");
        } else {
            result["option"] =
                json!({"grant":route["id"],"ability":trace["casting"],"dc":trace["dc"]});
        }
    }
    result
}

pub fn evaluate(rule: &ValidatedRule, request: &Value) -> Result<Value, EvaluationError> {
    let b = &rule.body;
    if request["ruleset_id"] != b["ruleset_id"] {
        return Err(WrongRuleset);
    }
    let facts = &request["facts"];
    let reads = &b["inputs"];
    if facts
        .as_object()
        .ok_or(InvalidRequest)?
        .keys()
        .any(|k| reads.get(k).is_none())
    {
        return Err(InvalidRequest);
    }
    for k in ["actor", "target", "action", "selected"] {
        if !typed(
            reads[k].as_str().ok_or(InvalidArtifact)?,
            facts.get(k).ok_or(InvalidRequest)?,
        ) {
            return Err(InvalidRequest);
        }
    }
    let routes: Vec<_> = b["decision"]["routes"]
        .as_array()
        .ok_or(InvalidArtifact)?
        .iter()
        .map(|route| route_result(route, facts, reads))
        .collect();
    let options: Vec<_> = routes.iter().filter_map(|r| r.get("option")).collect();
    let mut save = Value::Null;
    let status = if facts["selected"].is_null() {
        if options.is_empty() {
            "no_options"
        } else {
            "choose_grant"
        }
    } else if let Some(route) = routes.iter().find(|r| r["grant"] == facts["selected"]) {
        if route["status"] != "ready" {
            route["status"].as_str().unwrap_or("unresolved")
        } else if route["trace"]["encounter"] != true {
            "no_request"
        } else {
            save = json!({"actor":facts["actor"],"action":facts["action"],"target":facts["target"],
                "grant":route["grant"],"ability":route["trace"]["save_ability"],"dc":route["trace"]["dc"]});
            "request"
        }
    } else {
        "unknown_grant"
    };
    Ok(
        json!({"artifact":rule.artifact_digest,"rule":b["rule_id"],"version":b["rule_version"],
        "inputs":facts,"bindings":b["decision"]["binds"],"ruleset_id":b["ruleset_id"],"graph":b["compiler"]["revision"],"evidence":b["evidence"],"routes":routes,
        "options":options,"status":status,"save":save}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;

    // Synthetic artifact assembled independently of the private development ZIP.
    fn sample() -> (String, String) {
        let mut artifact = json!({
            "schema_version":"rules_formal_artifact_v2","ruleset_id":"sample",
            "review":{"disposition":"approved"},"evidence":{"units":{"unit":{}}},
            "inputs":{"actor":"id","action":"id","target":"id","selected":"optional_id","score":"integer"},
            "decision":{"routes":[{"id":"route","proof":{"rule":["unit"]},"values":{"offset":7},
                "steps":[["within_profile","copy",true],["consistent","copy",true],
                ["access","copy",true],["available","copy",true],["encounter","copy",true],
                ["casting","copy","source"],["save_ability","copy","recipient"],
                ["dc","add","@score","$offset"]]}]}
        });
        let pin = hex_sha256(&serde_json::to_vec(&artifact).unwrap());
        artifact["canonical_sha256"] = json!(pin);
        (artifact.to_string(), pin)
    }

    #[test]
    fn exact_approval_required() {
        let (bytes, pin) = sample();
        assert!(validate_artifact(&bytes).is_err());
        assert!(parsed_and_verified(&bytes, &[&pin]).is_ok());
        assert!(parsed_and_verified(&bytes.replace("offset\":7", "offset\":8"), &[&pin]).is_err());
        assert!(parsed_and_verified(&bytes.replace("approved", "pending"), &[&pin]).is_err());
    }

    #[test]
    fn explicit_choice_and_replay() {
        let (bytes, pin) = sample();
        let program = parsed_and_verified(&bytes, &[&pin]).unwrap();
        let mut input = json!({"ruleset_id":"sample","facts":{"actor":"a","action":"b","target":"c","selected":null,"score":4}});
        let options = evaluate(&program, &input).unwrap();
        assert!(options["save"].is_null());
        assert_eq!(options["options"][0]["dc"], 11);
        input["facts"]["selected"] = json!("route");
        let result = evaluate(&program, &input).unwrap();
        assert_eq!(result["save"]["ability"], "recipient");
        assert_eq!(result["save"]["dc"], 11);
        assert_eq!(result, evaluate(&program, &input).unwrap());
        input["facts"]["score"] = json!("4");
        assert_eq!(evaluate(&program, &input).unwrap()["status"], "unresolved");
        input["facts"]["unexpected"] = json!(1);
        assert_eq!(evaluate(&program, &input), Err(InvalidRequest));
        input["ruleset_id"] = json!("unrelated");
        assert_eq!(evaluate(&program, &input), Err(WrongRuleset));
    }
}

#[cfg(feature = "controls")]
pub mod lifecycle;

#[cfg(feature = "controls")]
pub mod damage;

#[cfg(feature = "controls")]
pub mod action_factory;

#[cfg(feature = "controls")]
pub mod consequences;
