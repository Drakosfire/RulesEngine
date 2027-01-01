//! The installed release supplies the entire set. A call selects one action
//! and reports its context, never executable content or replacement terms.
use super::*;
use std::collections::BTreeSet;

pub struct Roster {
    release: String,
    pin: String,
    programs: Value,
}

fn fingerprint(v: &Value) -> Result<()> {
    let s = key(v)?;
    check(s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
}

impl Roster {
    pub fn install(raw: &str, expected: &str) -> Result<Self> {
        let release = hex_sha256(raw.as_bytes());
        if release != expected {
            return Err(InvalidArtifact);
        }
        let mut root: Value = serde_json::from_str(raw).map_err(|_| InvalidArtifact)?;
        check(root["schema"] == "owned-attacks/1")?;
        fingerprint(&root["graph"])?;
        fingerprint(&root["source"])?;
        let programs = root["programs"].take();
        let total = programs.as_object().ok_or(InvalidArtifact)?.len();
        let mut seen = BTreeSet::new();
        for (actor, card) in root["actors"].as_object().ok_or(InvalidArtifact)? {
            key(&card["title"])?;
            key(&card["at"])?;
            let actions = card["actions"].as_object().ok_or(InvalidArtifact)?;
            check(!actions.is_empty() && num(&card["ac"])? > 0 && num(&card["hp"])? > 0)?;
            for (id, m) in actions {
                let p = &programs[id];
                let offer = &p["ports"]["offer"];
                let owner = if let Some(seq) = offer.get("sequence") {
                    let children =
                        linked::interaction::offer::sequence::children(offer, &programs)?;
                    check(
                        offer["cost"].is_object()
                            && children.keys().all(|k| actions.contains_key(*k)),
                    )?;
                    key(&seq["owner"])?
                } else {
                    key(&offer["profile"]["owner"])?
                };
                key(&m["title"])?;
                key(&m["at"])?;
                check(
                    seen.insert(id)
                        && !id.trim().is_empty()
                        && p["schema"] == "h4.action/1"
                        && p.get("steps").is_none()
                        && p["held"] == json!([])
                        && p["ports"].as_object().is_some_and(|ports| ports.len() == 1)
                        && owner == actor
                        && hash(p) == m["sha256"],
                )?;
            }
        }
        check(total > 0 && seen.len() == total)?;
        Ok(Self {
            release,
            pin: hash(&programs),
            programs,
        })
    }

    pub(super) fn posture(&self, source: &Value) -> Result<&Value> {
        check(
            source["release"] == self.release && source.as_object().is_some_and(|v| v.len() == 2),
        )?;
        linked::interaction::offer::posture(source, &self.programs)?.ok_or(InvalidRequest)
    }

    pub fn resolve(&self, life: &Life, policy: &Policy, request: &Value) -> Result<Value> {
        check(
            request.as_object().is_some_and(|m| m.len() == 2)
                && request["release"] == self.release
                && life.allocation == policy.digest,
        )?;
        let q = &request["query"];
        let id = key(&q["action"])?;
        let p = self.programs.get(id).ok_or(InvalidRequest)?;
        match execute(life, policy, &self.pin, id, p, q, &self.programs) {
            Err(InvalidRequest) => Ok(json!({"status":"hold"})),
            result => result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn admit(d: &Value) -> bool {
        Roster::install(&d.to_string(), &hash(d)).is_ok()
    }
    #[test]
    fn release_requires_exclusive_coverage_and_action_digests() {
        let p = json!({"schema":"h4.action/1","held":[],"ports":{"offer":{"profile":{"owner":"example"}}}});
        let data = json!({"schema":"owned-attacks/1","source":hash(&json!(0)),"graph":hash(&json!(1)),
         "actors":{"example":{"ac":12,"hp":14,"title":"A","at":"one","actions":{"origin":{"title":"a","at":"two","sha256":hash(&p)}}}},
         "programs":{"origin":p}});
        assert!(admit(&data));
        assert!(Roster::install(&data.to_string(), "wrong").is_err());
        let mut orphan = data.clone();
        orphan["programs"]["other"] = p;
        assert!(!admit(&orphan));
        let mut changed = data.clone();
        changed["programs"]["origin"]["ports"]["offer"]["profile"]["bonus"] = json!(9);
        assert!(!admit(&changed));
        let mut other = data.clone();
        other["actors"]["different"] = data["actors"]["example"].clone();
        assert!(!admit(&other));
        other["actors"].as_object_mut().unwrap().remove("example");
        assert!(!admit(&other));
        let mut held = data;
        held["programs"]["origin"]["held"] = json!(["unresolved"]);
        held["actors"]["example"]["actions"]["origin"]["sha256"] =
            json!(hash(&held["programs"]["origin"]));
        assert!(!admit(&held));
    }

    #[test]
    fn repeated_action_requires_its_own_installed_child() {
        let cost = json!({"pool":"action","amount":1});
        let child = json!({"schema":"h4.action/1","held":[],"ports":{"offer":{"profile":{"owner":"a"},"cost":cost}}});
        let sequence = json!({"child":"one","owner":"a","count":2,"sha256":hash(&child)});
        let parent = json!({"schema":"h4.action/1","held":[],"ports":{"offer":{"sequence":sequence,"cost":cost}}});
        let data = json!({"schema":"owned-attacks/1","source":hash(&json!(0)),"graph":hash(&json!(1)),
         "actors":{"a":{"ac":12,"hp":14,"title":"A","at":"one","actions":{"one":{"title":"a","at":"two","sha256":hash(&child)},"many":{"title":"b","at":"three","sha256":hash(&parent)}}}},
         "programs":{"one":child,"many":parent}});
        assert!(admit(&data));
        for (field, value) in [
            ("owner", json!("b")),
            ("count", json!(1)),
            ("child", json!("missing")),
            ("sha256", json!(hash(&parent))),
        ] {
            let mut bad = data.clone();
            bad["programs"]["many"]["ports"]["offer"]["sequence"][field] = value;
            bad["actors"]["a"]["actions"]["many"]["sha256"] = json!(hash(&bad["programs"]["many"]));
            assert!(!admit(&bad));
        }
        let mut moved = data.clone();
        moved["actors"]["b"] = data["actors"]["a"].clone();
        moved["actors"]["a"]["actions"]
            .as_object_mut()
            .unwrap()
            .remove("many");
        moved["actors"]["b"]["actions"]
            .as_object_mut()
            .unwrap()
            .remove("one");
        assert!(!admit(&moved));
    }
}
