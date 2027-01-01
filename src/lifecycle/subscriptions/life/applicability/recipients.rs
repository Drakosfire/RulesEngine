//! Qualify a recipient against alternative *observed* source facts.
//! A positive witness is sufficient. A negative decision requires a
//! complete set for every relevant role. This never grants an item.
use super::{json, Deserialize, Report, Selector, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

const PIN: &str = "1129488cd8e76c446f98a2e05bb9c2f2012c83fb2947bca952074b60ef34a701";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    state: String,
    evidence: String,
    selectors: Vec<Selector>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Observation {
    role: String,
    values: Vec<String>,
    complete: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    actor: String,
    source: String,
    facts: Vec<Observation>,
}

pub struct Requirements {
    routes: BTreeMap<String, Policy>,
    roles: BTreeSet<String>,
}

fn valid(s: &str) -> bool {
    !s.is_empty() && s.len() <= 256 && s.trim() == s
}

impl Requirements {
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
        let port = &mut program["ports"]["recipient_requirements"];
        if port["op"] != "select_sources" {
            return None;
        }
        Self::build(serde_json::from_value(port["routes"].take()).ok()?)
    }

    fn build(routes: BTreeMap<String, Policy>) -> Option<Self> {
        let mut roles = BTreeSet::new();
        if routes.is_empty() {
            return None;
        }
        for (source, p) in &routes {
            if !valid(source) || !valid(&p.evidence) {
                return None;
            }
            match p.state.as_str() {
                "restricted" if !p.selectors.is_empty() => (),
                "required" | "no_header_requirement" if p.selectors.is_empty() => (),
                _ => return None,
            }
            let mut alternatives = BTreeSet::new();
            for s in &p.selectors {
                let [(op, field, arg)] = s.tests.as_slice() else {
                    return None;
                };
                let term = arg.as_str()?;
                if &s.source != source
                    || !valid(&s.kind)
                    || !valid(&s.rule)
                    || !valid(&s.provider)
                    || op != "eq"
                    || field != "value"
                    || !valid(term)
                    || term.starts_with('@')
                    || !alternatives.insert((&s.kind, term))
                {
                    return None;
                }
                roles.insert(s.kind.clone());
            }
        }
        Some(Self { routes, roles })
    }

    pub fn evaluate(&self, input: Value) -> Option<Value> {
        if !input.get("facts")?.as_array()?.iter().all(Value::is_object) {
            return None;
        }
        let q: Request = serde_json::from_value(input).ok()?;
        let p = self.routes.get(&q.source)?;
        if !valid(&q.actor) || q.facts.len() > self.roles.len() {
            return None;
        }
        let mut facts = BTreeMap::new();
        for obs in &q.facts {
            if !self.roles.contains(&obs.role)
                || obs.values.len() > 256
                || !obs.values.iter().all(|v| valid(v))
                || obs.values.iter().collect::<BTreeSet<_>>().len() != obs.values.len()
                || facts.insert(&obs.role, obs).is_some()
            {
                return None;
            }
        }
        let mut report = Report::default();
        let mut missing = BTreeSet::new();
        let mut matches = Vec::new();
        for s in &p.selectors {
            let Some(obs) = facts.get(&s.kind) else {
                missing.insert(&s.kind);
                continue;
            };
            if !obs.complete {
                missing.insert(&s.kind);
            }
            for value in &obs.values {
                if report
                    .test(s, &q.actor, &q.source, json!({"value":value}), None)
                    .ok()?
                {
                    matches.push(
                        json!({"role":s.kind,"value":value,"rule":s.rule,"provider":s.provider}),
                    );
                }
            }
        }
        let decision = match p.state.as_str() {
            "no_header_requirement" => "unspecified",
            "required" => "unrestricted",
            _ if !matches.is_empty() => {
                missing.clear();
                "applies"
            }
            _ if !missing.is_empty() => "unknown",
            _ => "excluded",
        };
        Some(
            json!({"actor":q.actor,"source":q.source,"evidence":p.evidence,"decision":decision,"matches":matches,"missing":missing}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn terms() -> Requirements {
        Requirements::build(serde_json::from_value(json!({"seal":{"state":"restricted","evidence":"test","selectors":[
            {"source":"seal","kind":"guild","provider":"keepers","rule":"membership","tests":[["eq","value","keepers"]]},
            {"source":"seal","kind":"award","provider":"star","rule":"honour","tests":[["eq","value","star"]]}
        ]}})).unwrap()).unwrap()
    }
    fn trial(facts: Value) -> Option<Value> {
        terms().evaluate(json!({"actor":"candidate","source":"seal","facts":facts}))
    }
    #[test]
    fn open_sets_only_support_positive_decisions() {
        let empty = json!({"role":"award","complete":true,"values":[]});
        let mut other = json!({"role":"guild","complete":false,"values":["other"]});
        assert_eq!(
            trial(json!([empty, other])).unwrap()["missing"],
            json!(["guild"])
        );
        other["complete"] = json!(true);
        assert_eq!(
            trial(json!([empty, other])).unwrap()["decision"],
            "excluded"
        );
        let found = json!({"role":"guild","complete":false,"values":["keepers"]});
        let yes = trial(json!([found])).unwrap();
        assert_eq!(yes["decision"], "applies");
        assert_eq!(yes["missing"], json!([]));
        let both =
            trial(json!([found,{"role":"award","complete":true,"values":["star"]}])).unwrap();
        assert_eq!(both["matches"].as_array().unwrap().len(), 2);
    }
    #[test]
    fn malformed_evidence_never_falls_back() {
        let empty = json!({"role":"award","complete":true,"values":[]});
        assert!(trial(json!([empty, empty])).is_none());
        assert!(trial(json!([{"role":"guild","values":["keepers"]}])).is_none());
        assert!(trial(json!([{"role":"unknown","values":[],"complete":true}])).is_none());
        assert!(
            trial(json!([{"role":"award","values":["star","star"],"complete":true}])).is_none()
        );
        assert!(trial(json!([["guild", ["keepers"], true]])).is_none());
        assert!(Requirements::admit("{}").is_none());
    }
}
