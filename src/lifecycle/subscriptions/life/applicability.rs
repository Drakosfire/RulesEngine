//! Offline applicability on a trusted, separately pinned actor projection.
//! One interpreter for entry, ongoing grant and interruption predicates.
pub mod interactions;
pub mod recipients;
use super::*;
use crate::operations::apply;

#[derive(Deserialize)]
struct Selector {
    source: String,
    kind: String,
    rule: String,
    provider: String,
    tests: Vec<(String, String, Value)>,
}
#[derive(Deserialize)]
struct Plan {
    selectors: Vec<Selector>,
    pins: Map<String, String>,
    termination: String,
}
pub struct Applicability {
    plan: Plan,
    digest: String,
    ruleset: String,
}
pub fn admit(raw: &str) -> Result<Applicability> {
    let a = parsed_and_verified(raw, &include!("applicability.in"))?;
    let step = &a.body["decision"]["routes"][0]["steps"][0];
    if step["op"] != "select_sources" {
        return Err(InvalidArtifact);
    }
    Ok(Applicability {
        plan: serde_json::from_value(step.clone()).map_err(|_| InvalidArtifact)?,
        digest: a.artifact_digest,
        ruleset: a.body["ruleset_id"].as_str().ok_or(InvalidArtifact)?.into(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    key: String,
    source: String,
    kind: String,
    damage_types: Vec<String>,
    qualifiers: Vec<String>,
    bypasses: Vec<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Row {
    origin: String,
    features: Vec<String>,
    features_complete: bool,
    defenses: Vec<Entry>,
    defenses_complete: bool,
    hp: Option<u32>,
    maximum: Option<u32>,
    temporary: u32,
    waiting: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Effect {
    source: String,
    targets: Vec<String>,
    concentration: bool,
    rule: Option<String>,
    choice: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    schema: String,
    world: String,
    encounter: String,
    revision: u64,
    record: String,
    review: String,
    ruleset: String,
    tick: u64,
    actors: Map<String, Row>,
    effects: Map<String, Effect>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Trial {
    snapshot: Value,
    expected: String,
    caster: String,
    cast: damage::Cast,
    scopes: Map<String, Scope>,
    ledger: Set<String>,
}
#[derive(Default, Serialize)]
struct Report {
    decisions: Vec<Value>,
    missing: Vec<Value>,
    maintenance: Map<String, Value>,
}
impl Report {
    fn need(&mut self, actor: &str, source: &str, fact: &str) {
        self.missing
            .push(json!({"actor":actor,"source":source,"fact":fact}))
    }
    fn test(
        &mut self,
        s: &Selector,
        id: &str,
        source: &str,
        facts: Value,
        extra: Option<&str>,
    ) -> Result<bool> {
        // False wins over unknown. An unrelated target never owes a choice.
        let mut missing = None;
        let mut excluded = None;
        for (op, key, arg) in &s.tests {
            let rhs = arg
                .as_str()
                .and_then(|x| x.strip_prefix('@'))
                .map_or(arg, |k| &facts[k]);
            let lhs = &facts[key];
            if lhs.is_null() || rhs.is_null() {
                missing.get_or_insert(key.as_str());
                continue;
            }
            if apply(op, &[lhs.clone(), rhs.clone()]) != Some(json!(true)) {
                if key == "choice" {
                    missing = Some("eligible_choice");
                    break;
                }
                excluded = Some(key.as_str());
                break;
            }
        }
        let (decision, reason) = if let Some(key) = excluded {
            ("excluded", key)
        } else if let Some(key) = missing.or(extra) {
            self.need(id, source, key);
            ("unknown", key)
        } else {
            ("applies", "matched")
        };
        self.decisions.push(json!({"actor":id,"source":source,"rule":s.rule,"provider":s.provider,"decision":decision,"reason":reason,"facts":facts}));
        Ok(decision == "applies")
    }
}
impl Plan {
    fn defenses(
        &self,
        snap: &Snapshot,
        id: &str,
        row: &Row,
        kind: &str,
        report: &mut Report,
    ) -> Result<Vec<Value>> {
        let mut defenses = vec![];
        if !row.defenses_complete {
            report.need(id, &row.origin, "defense_coverage")
        }
        for entry in &row.defenses {
            let source = json!(["entry", entry.source, entry.key]).to_string();
            let Some(s) = self
                .selectors
                .iter()
                .find(|s| s.source == "entry" && s.kind == entry.kind)
            else {
                report.need(id, &source, "interaction_kind");
                continue;
            };
            let unresolved = if !entry.qualifiers.is_empty() {
                Some("qualifiers")
            } else if !entry.bypasses.is_empty() {
                Some("bypasses")
            } else {
                None
            };
            let types: Vec<_> = entry
                .damage_types
                .iter()
                .map(|v| v.to_ascii_lowercase())
                .collect();
            let facts = json!({"kind":entry.kind,"damage_type":kind.to_ascii_lowercase(),"types":types,
                "qualifiers":entry.qualifiers,"bypasses":entry.bypasses});
            if report.test(s, id, &source, facts, unresolved)? {
                defenses.push(json!({"source":source,"kind":s.kind,"damage_type":kind}));
            }
        }
        for (key, e) in &snap.effects {
            for s in self.selectors.iter().filter(|s| s.source == "effect") {
                let facts = json!({"actor":id,"targets":e.targets,"choice":e.choice,"damage_type":kind,"action":e.rule,"source":e.source});
                let unresolved = (!e.concentration).then_some("maintenance");
                if report.test(s, id, key, facts, unresolved)? {
                    defenses.push(json!({"source":json!(["effect",key]).to_string(),"kind":s.kind,"damage_type":kind}));
                }
            }
        }
        Ok(defenses)
    }

    fn interruption(
        &self,
        sub: &Subscription,
        snap: &Snapshot,
        id: &str,
        result: &Value,
        report: &mut Report,
    ) -> Result<()> {
        let row = &snap.actors[id];
        let hit = &result["allocation"]["targets"][id];
        let taken = hit["taken"].as_u64().ok_or(InvalidRequest)?;
        let actor = &result["life"][id];
        let cause = if actor["dead"] == true {
            "dies"
        } else if actor["incapacitated"] == true {
            "incapacitated"
        } else if taken > 0 {
            "damage"
        } else {
            "none"
        };
        for (key, e) in &snap.effects {
            if !e.concentration || e.source != id {
                continue;
            }
            let mut protected = false;
            for s in self.selectors.iter().filter(|s| s.source == "feature") {
                let known = row.features_complete || row.features.contains(&s.rule);
                let facts = json!({"action":e.rule,"cause":cause,"feature":s.rule,"features":known.then_some(&row.features),"origin":row.origin});
                protected |= report.test(s, id, key, facts, None)?;
            }
            let decision = if sub.rules.interrupts.contains(cause) {
                json!({"kind":"end","cause":cause,"rule":self.termination})
            } else if hit["reason"] == "numeric_zero" {
                report.need(id, key, "zero_adjusted_damage_trigger");
                continue;
            } else if taken == 0 {
                json!({"kind":"unchanged"})
            } else if protected {
                json!({"kind":"protected"})
            } else {
                json!({"kind":"check","ability":sub.rules.ability,"dc":sub.rules.dc.dc(taken)})
            };
            report.maintenance.insert(key.clone(), decision);
        }
        Ok(())
    }
}

impl Applicability {
    pub fn evaluate(
        &self,
        life: &Life,
        sub: &Subscription,
        policy: &Policy,
        spell: &damage::Program,
        trial: Trial,
    ) -> Result<Value> {
        let Trial {
            snapshot,
            expected,
            caster,
            cast,
            mut scopes,
            ledger,
        } = trial;
        let pins = &self.plan.pins;
        if pins["subscription"] != sub.digest
            || pins["life"] != life.digest
            || pins["allocation"] != policy.digest
            || pins["damage"] != spell.digest
        {
            return Err(InvalidArtifact);
        }
        if hex_sha256(snapshot.to_string().as_bytes()) != expected {
            return Err(InvalidRequest);
        }
        let snap: Snapshot = serde_json::from_value(snapshot).map_err(|_| InvalidRequest)?;
        if snap.schema != "combat_actor_snapshot_v1"
            || snap.ruleset != self.ruleset
            || snap.revision == 0
            || snap.world.is_empty()
            || snap.encounter.is_empty()
            || snap.record.len() != 64
            || snap.review.len() != 64
            || snap.actors.get(&caster).is_none_or(|a| a.waiting)
            || scopes.len() != cast.targets.len()
        {
            return Err(InvalidRequest);
        }
        let mut holders = Set::new();
        for e in snap.effects.values() {
            if !snap.actors.contains_key(&e.source)
                || e.targets.iter().any(|id| !snap.actors.contains_key(id))
                || (e.concentration && !holders.insert(&e.source))
            {
                return Err(InvalidRequest);
            }
        }
        // Validate the complete occurrence before a missing fact can mask bad inputs.
        spell.resolve(cast.clone(), &mut ledger.clone())?;
        let mut report = Report::default();
        let mut states = vec![];
        let mut actors = Map::new();
        for id in &cast.targets {
            let row = snap.actors.get(id).ok_or(InvalidRequest)?;
            if row.waiting {
                return Err(InvalidRequest);
            }
            let scope = scopes.remove(id).ok_or(InvalidRequest)?;
            let (Some(hp), Some(maximum)) = (row.hp, row.maximum) else {
                report.need(id, &row.origin, "hp");
                continue;
            };
            if hp == 0 {
                report.need(id, &row.origin, "previous_life_state");
                continue;
            }
            if hp > maximum {
                return Err(InvalidRequest);
            }
            let defenses = if cast.prevented(id, spell) {
                vec![]
            } else {
                let mut all = vec![];
                for kind in spell.kinds() {
                    all.extend(self.plan.defenses(&snap, id, row, kind, &mut report)?);
                }
                all
            };
            states.push(
                serde_json::from_value(json!({"target":id,"hp":hp,"maximum":maximum,
                "temporary":row.temporary,"defenses":defenses,"adjustments":[]}))
                .map_err(|_| InvalidRequest)?,
            );
            actors.insert(
                id.clone(),
                serde_json::from_value(json!({"scope":scope})).map_err(|_| InvalidRequest)?,
            );
        }
        let mut proposal = None;
        if report.missing.is_empty() {
            let request = Request {
                tick: snap.tick.checked_add(1).ok_or(InvalidRequest)?,
                effects: vec![],
                terminal: Map::new(),
                answers: vec![],
                ledger,
            };
            let result = life.resolve(
                sub,
                policy,
                Some(spell),
                &[],
                Batch {
                    request,
                    actors,
                    hit: None,
                    maximum_zero: None,
                    cast: Some(cast),
                    states: Some(states),
                    critical: false,
                    rulings: Map::new(),
                },
            )?;
            for id in result["life"].as_object().ok_or(InvalidRequest)?.keys() {
                self.plan
                    .interruption(sub, &snap, id, &result, &mut report)?;
            }
            if report.missing.is_empty() {
                proposal = Some(json!({"allocation":result["allocation"],"life":result["life"]}));
            } else {
                report.maintenance.clear()
            }
        }
        Ok(
            json!({"artifact":self.digest,"snapshot":expected,"revision":snap.revision,"caster":caster,"report":report,"proposal":proposal}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_facts_are_scoped() {
        let rule = Selector {
            rule: "r".into(),
            source: "effect".into(),
            kind: "k".into(),
            provider: "p".into(),
            tests: vec![
                ("in".into(), "actor".into(), json!("@targets")),
                ("eq".into(), "type".into(), json!("@choice")),
            ],
        };
        let mut report = Report::default();
        for id in ["other", "target"] {
            let facts = json!({"actor":id,"targets":["target"],"type":"test","choice":null});
            assert!(!report.test(&rule, id, "grant", facts, None).unwrap());
        }
        assert_eq!(report.missing.len(), 1);
        assert_eq!(report.missing[0]["actor"], "target")
    }
}
