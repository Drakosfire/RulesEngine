//! A frozen batch can be resumed with accumulated replies. Only a settled
//! proposal exposes actor changes, effect frames or the candidate ledger.
use super::Answer as RollAnswer;
use super::*;

pub struct Compiled {
    digest: String,
    routes: Value,
    engine: Engine,
}
pub fn admit(raw: &str, engine: Engine) -> Result<Compiled> {
    admit_pinned(raw, engine, &include!("multitarget.in"))
}
pub fn admit_release(
    raw: &str,
    engine: Engine,
    factory: &crate::action_factory::SaveFactory,
) -> Result<Compiled> {
    admit_pinned(raw, engine, &[factory.batch_pin()?])
}
fn admit_pinned(raw: &str, engine: Engine, pins: &[&str]) -> Result<Compiled> {
    let artifact = parsed_and_verified(raw, pins)?;
    let routes = artifact.body["decision"]["routes"].clone();
    for route in routes.as_array().ok_or(InvalidArtifact)? {
        let step = &route["steps"][0];
        if step["op"] != "compose_cast" || step["composition"] != engine.digest {
            return Err(InvalidArtifact);
        }
    }
    Ok(Compiled {
        digest: artifact.artifact_digest,
        routes,
        engine,
    })
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TypeAnswer {
    tag: String,
    matches: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipient {
    // Scoped context only. Never leak the initial save's mode into
    // concentration, a secondary check or another recipient.
    #[serde(default)]
    initial_advantage: bool,
    type_answer: Option<TypeAnswer>,
    observation: Option<damage::Observation>,
    scope: Scope,
    bonuses: Map<String, i32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventInput {
    snapshot: Value,
    expected: String,
    caster: String,
    cast: Value,
    dc: u32,
    targets: Vec<String>,
    facts: Map<String, Recipient>,
    ledger: Set<String>,
    histories: Map<String, Value>,
    repeat_dc: Map<String, u32>,
    answers: Map<String, RollAnswer>,
}
/// Bind the answer to the exact type asked about. The operation comes only
/// from the admitted program and cannot be asserted by an actor snapshot.
fn initial_modifier(step: &Value, facts: &Recipient) -> Result<Option<Contribution>> {
    match (step.get("type_save"), &facts.type_answer) {
        (None, None) => Ok(None),
        (Some(term), Some(answer)) => {
            let op = term["op"].as_str().ok_or(InvalidArtifact)?;
            if !matches!(op, "fail" | "disadvantage")
                || term["type"].as_str().is_none_or(str::is_empty)
            {
                return Err(InvalidArtifact);
            }
            if term["type"] != answer.tag {
                return Err(InvalidRequest);
            }
            Ok(answer.matches.then(|| Contribution {
                source: answer.tag.clone(),
                kind: "creature_type".into(),
                rule: answer.tag.clone(),
                abilities: vec![],
                op: op.into(),
                value: 0,
            }))
        }
        _ => Err(InvalidRequest),
    }
}
struct Session {
    context: String,
    answers: Map<String, RollAnswer>,
    rolls: Map<String, Value>,
    missing: Vec<Value>,
}
impl Session {
    fn finish(self, proposal: Option<Value>) -> Result<Value> {
        if !self.answers.is_empty() {
            return Err(InvalidRequest);
        }
        Ok(
            json!({"context":self.context,"rolls":self.rolls,"missing":self.missing,"settled":proposal.is_some(),"proposal":proposal}),
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn ask(
        &mut self,
        plan: &Composition,
        actor: &str,
        roll: Roll,
        facts: &Recipient,
        selection: &Selection,
        snap: &Snapshot,
        conditions: &Set<String>,
        exception: Option<&Contribution>,
    ) -> Result<Option<Value>> {
        let forced = exception.is_some_and(|c| c.op == "fail");
        let Some(base) = (if forced {
            Some(&0)
        } else {
            facts.bonuses.get(roll.ability)
        }) else {
            self.missing.push(json!([actor, roll.ability, "base"]));
            return Ok(None);
        };
        let mut sources = vec![];
        if let Some(c) = exception {
            sources.push((c.source.as_str(), c));
        }
        for c in &plan.contributions {
            if c.kind == "condition" && conditions.contains(&c.source) {
                sources.push((c.source.as_str(), c))
            }
            if c.kind == "effect" {
                for key in &selection.applies {
                    if snap.effects[key].rule.as_ref() == Some(&c.source) {
                        sources.push((key.as_str(), c))
                    }
                }
            }
        }
        let key = roll.stage.to_string();
        let result = plan.save(
            Roll {
                base: base.checked_add(roll.base).ok_or(InvalidRequest)?,
                ..roll
            },
            &sources,
            &mut self.answers,
        )?;
        self.rolls.insert(key, result.clone());
        Ok(result.get("success").map(|_| result.clone()))
    }
}

fn membership(
    snapshot: &Value,
    snap: &Snapshot,
    id: &str,
    ended: &Set<String>,
) -> Result<Selection> {
    let mut rows = vec![];
    for (key, e) in &snap.effects {
        if !e.targets.iter().any(|t| t == id) || ended.contains(key) {
            continue;
        }
        let span = snapshot["spans"].get(key).ok_or(InvalidRequest)?;
        rows.push(Instance {
            id: key.clone(),
            spell: e.rule.clone().ok_or(InvalidRequest)?,
            start: decode(&span["start"])?,
            end: None,
            potency: decode(&span["potency"])?,
            cast_order: decode(&span["cast_order"])?,
        });
    }
    select(&rows, None)
}
fn history_check(input: &EventInput, snap: &Snapshot, programs: &[Program]) -> Result<()> {
    let mut holders = Set::new();
    for (id, e) in &snap.effects {
        if !snap.actors.contains_key(&e.source)
            || e.targets.iter().any(|k| !snap.actors.contains_key(k))
            || (e.concentration && !holders.insert(&e.source))
            || input.cast["id"] == *id
        {
            return Err(InvalidRequest);
        }
        if e.rule.is_none() || e.targets.iter().collect::<Set<_>>().len() != e.targets.len() {
            return Err(InvalidRequest);
        }
        let program = programs.iter().find(|p| Some(&p.action) == e.rule.as_ref());
        if let Some(p) = program {
            let history: Encounter = decode(input.histories.get(id).ok_or(InvalidRequest)?)?;
            let (frame, _, _) = reconstruct(p, &history)?;
            if !e.concentration
                || !frame.maintained
                || frame.tick > snap.tick
                || history.owner != e.source
                || history.cast != *id
                || history.targets.keys().collect::<Set<_>>()
                    != e.targets.iter().collect::<Set<_>>()
            {
                return Err(InvalidRequest);
            }
        } else if input.histories.contains_key(id) {
            return Err(InvalidRequest);
        }
    }
    if input
        .histories
        .keys()
        .any(|k| !snap.effects.contains_key(k))
    {
        return Err(InvalidRequest);
    }
    Ok(())
}
enum Payload<'a> {
    Damage(
        &'a damage::Program,
        Option<&'a crate::action_factory::SaveFactory>,
    ),
    Condition(&'a crate::action_factory::SaveFactory),
}
impl Compiled {
    pub fn evaluate(
        &self,
        life: &Life,
        sub: &Subscription,
        policy: &Policy,
        spell: &damage::Program,
        programs: &[Program],
        raw: Value,
    ) -> Result<Value> {
        self.resolve(
            life,
            sub,
            policy,
            Payload::Damage(spell, None),
            programs,
            raw,
        )
    }
    pub fn funded_damage(
        &self,
        life: &Life,
        sub: &Subscription,
        policy: &Policy,
        spell: &damage::Program,
        factory: &crate::action_factory::SaveFactory,
        raw: Value,
    ) -> Result<Value> {
        if factory.batch_pin()? != self.digest {
            return Err(InvalidArtifact);
        }
        self.resolve(
            life,
            sub,
            policy,
            Payload::Damage(spell, Some(factory)),
            &[],
            raw,
        )
    }
    pub fn condition(
        &self,
        life: &Life,
        sub: &Subscription,
        policy: &Policy,
        factory: &crate::action_factory::SaveFactory,
        raw: Value,
    ) -> Result<Value> {
        if factory.batch_pin()? != self.digest {
            return Err(InvalidArtifact);
        }
        self.resolve(life, sub, policy, Payload::Condition(factory), &[], raw)
    }
    fn resolve(
        &self,
        life: &Life,
        sub: &Subscription,
        policy: &Policy,
        payload: Payload<'_>,
        programs: &[Program],
        mut raw: Value,
    ) -> Result<Value> {
        let mut input: EventInput = decode(&raw)?;
        // Only secondary selection gives the first recipient a distinct role.
        let anchor = match &payload {
            Payload::Damage(p, _) if p.selected() => input.targets.first().cloned(),
            _ => None,
        };
        input.targets.sort();
        let ids = &input.targets;
        let snap: Snapshot = decode(&input.snapshot["base"])?;
        let selectors = &self.engine.selectors;
        let rules = &selectors.plan;
        let plan = &self.engine.plan;
        let pins = &rules.pins;
        if pins["subscription"] != sub.digest
            || pins["life"] != life.digest
            || pins["allocation"] != policy.digest
        {
            return Err(InvalidArtifact);
        }
        let factory = match &payload {
            Payload::Damage(_, f) => *f,
            Payload::Condition(f) => Some(*f),
        };
        let (spell, step) = match payload {
            Payload::Damage(spell, _) => {
                let route = self
                    .routes
                    .as_array()
                    .ok_or(InvalidArtifact)?
                    .iter()
                    .find(|r| r["id"] == input.cast["action"])
                    .ok_or(InvalidRequest)?;
                let step = &route["steps"][0];
                if step["damage"] != spell.digest || (step["scope"] == "one" && ids.len() != 1) {
                    return Err(InvalidRequest);
                }
                (Some(spell), step.clone())
            }
            Payload::Condition(factory) => {
                let grant = &input.cast["grant"];
                let quote = factory.quote(grant)?;
                let cast_id = input.cast["id"].as_str().ok_or(InvalidRequest)?;
                let immunity = input.cast["immune"].as_object().ok_or(InvalidRequest)?;
                if input.cast.as_object().is_none_or(|o| o.len() != 3)
                    || cast_id.trim().is_empty()
                    || cast_id.len() > 128
                    || input.ledger.contains(cast_id)
                    || quote.get("on_failure").is_none()
                    || quote["status"] != "quoted"
                    || grant["actor"] != input.caster
                    || grant["dc"] != input.dc
                    || immunity.len() != ids.len()
                    || ids.iter().any(|id| {
                        !input.cast["immune"][id].is_boolean()
                            || input.facts.get(id).is_none_or(|r| r.observation.is_some())
                    })
                    || !input.repeat_dc.is_empty()
                {
                    return Err(InvalidRequest);
                }
                (None, quote)
            }
        };
        if hash(&input.snapshot) != input.expected
            || input.snapshot["schema"] != "combat_interactions_v1"
            || snap.schema != "combat_actor_snapshot_v1"
            || snap.ruleset != selectors.ruleset
            || snap.revision == 0
            || snap.world.is_empty()
            || snap.encounter.is_empty()
            || snap.actors.get(&input.caster).is_none_or(|r| r.waiting)
            || ids.is_empty()
            || ids.iter().ne(input.facts.keys())
            || input.dc == 0
            || input.cast.get("saves").is_some()
            || input.cast.get("targets").is_some()
        {
            return Err(InvalidRequest);
        }
        history_check(&input, &snap, programs)?;
        raw["answers"] = Value::Null;
        raw["targets"] = json!(ids);
        if let Some(first) = &anchor {
            raw["anchor"] = json!(first);
        }
        let context = hash(&json!([self.digest, raw]));
        let mut session = Session {
            context: context.clone(),
            answers: input.answers,
            rolls: Map::new(),
            missing: vec![],
        };
        let ability = step["ability"].as_str().ok_or(InvalidArtifact)?;
        let mut cast = input.cast;
        if let Some(spell) = spell {
            cast["targets"] = json!(ids);
            cast["saves"] = json!(ids
                .iter()
                .map(|id| json!({"target":id,"success":false}))
                .collect::<Vec<_>>());
            spell.resolve(decode(&cast)?, &mut input.ledger.clone())?;
        }
        let mut visible = input.snapshot["base"].clone();
        let mut saves = vec![];
        let mut chosen = Map::new();
        let mut conditions = Map::new();
        for id in ids {
            let row = snap.actors.get(id).ok_or(InvalidRequest)?;
            if row.waiting {
                return Err(InvalidRequest);
            }
            let selected = membership(&input.snapshot, &snap, id, &Set::new())?;
            let labels: Set<String> = decode(&input.snapshot["conditions"][id])?;
            if !selected.unresolved.is_empty() {
                session.missing.push(json!([id, selected.reasons]));
                continue;
            }
            let known = |kind: &str, key: &str| {
                plan.contributions
                    .iter()
                    .any(|c| c.kind == kind && c.source == key)
            };
            for label in &labels {
                if !known("condition", label) {
                    session.missing.push(json!([id, "condition", label]))
                }
            }
            for key in &selected.applies {
                let rule = snap.effects[key].rule.as_ref().ok_or(InvalidRequest)?;
                let defense = rules.selectors.iter().any(|s| {
                    s.source == "effect"
                        && s.tests
                            .iter()
                            .any(|(op, k, v)| op == "eq" && k == "action" && v == rule)
                });
                if !known("effect", rule) && !defense && !input.histories.contains_key(key) {
                    session.missing.push(json!([id, "provider", key]))
                }
            }
            for key in &selected.suppressed {
                if input.histories.contains_key(key) {
                    session
                        .missing
                        .push(json!([id, "suppressed lifecycle", key]))
                }
                visible["effects"][key]["targets"]
                    .as_array_mut()
                    .ok_or(InvalidRequest)?
                    .retain(|v| v != id);
            }
            conditions.insert(id.clone(), labels);
            chosen.insert(id.clone(), selected);
        }
        if !session.missing.is_empty() {
            return session.finish(None);
        }
        for id in ids {
            let stage = json!(["initial", id]).to_string();
            let mut exception = initial_modifier(&step, &input.facts[id])?;
            if let Some(programs) = input.snapshot["recipient_grants"].get(id) {
                for program in programs.as_array().ok_or(InvalidRequest)? {
                    let term = factory.ok_or(InvalidRequest)?.recipient_term(program)?;
                    if term["on_failure"]["automatic_save_failure"]
                        .as_array()
                        .ok_or(InvalidArtifact)?
                        .iter()
                        .any(|s| {
                            s.as_str()
                                .is_some_and(|name| name.eq_ignore_ascii_case(ability))
                        })
                    {
                        exception = Some(Contribution {
                            source: decode(program)?,
                            kind: "condition".into(),
                            rule: decode(&term["on_failure"]["name"])?,
                            abilities: vec![],
                            op: "fail".into(),
                            value: 0,
                        });
                    }
                }
            }
            let mut initial_plan = plan.clone();
            let mut initial_labels = conditions[id].clone();
            if input.facts[id].initial_advantage {
                let key = format!("context:initial:{id}");
                initial_labels.insert(key.clone());
                initial_plan.contributions.push(Contribution {
                    source: key,
                    kind: "condition".into(),
                    rule: "initial advantage".into(),
                    abilities: vec![],
                    op: "advantage".into(),
                    value: 0,
                });
            }
            if let Some(answer) = session.ask(
                &initial_plan,
                id,
                Roll {
                    stage: &stage,
                    ability,
                    base: match spell {
                        Some(program) => program.initial_bonus(
                            input.facts[id].observation.as_ref(),
                            anchor.as_ref() == Some(id),
                        )?,
                        None => 0,
                    },
                    dc: input.dc,
                    context: &context,
                },
                &input.facts[id],
                &chosen[id],
                &snap,
                &initial_labels,
                exception.as_ref(),
            )? {
                saves.push(json!({"target":id,"success":answer["success"]}));
            }
        }
        if saves.len() != ids.len() {
            return session.finish(None);
        }
        let Some(spell) = spell else {
            let applied = ids
                .iter()
                .zip(&saves)
                .filter(|(id, r)| r["success"] == false && cast["immune"][*id] == false)
                .map(|(id, _)| id)
                .collect::<Vec<_>>();
            return session.finish(Some(
                json!({"cast":cast["id"],"source":input.caster,"action":cast["grant"]["action"],
                "payment":step["payment"],"artifact":step["program"],"condition":step["on_failure"],
                "targets":applied,"saves":saves}),
            ));
        };
        cast["saves"] = json!(saves);
        let complete: damage::Cast = decode(&cast)?;
        let filtered: Snapshot = decode(&visible)?;
        let mut report = Report::default();
        let mut states = vec![];
        let mut actors = Map::new();
        for id in ids {
            let row = &snap.actors[id];
            let (Some(hp), Some(max)) = (row.hp, row.maximum) else {
                report.need(id, &row.origin, "hp");
                continue;
            };
            if hp == 0 {
                report.need(id, &row.origin, "prior life");
                continue;
            }
            let defenses = if complete.prevented(id, spell) {
                vec![]
            } else {
                let mut all = vec![];
                for kind in spell.kinds() {
                    all.extend(rules.defenses(&filtered, id, row, kind, &mut report)?);
                }
                all
            };
            states.push(json!({"target":id,"hp":hp,"maximum":max,"temporary":row.temporary,"defenses":defenses,"adjustments":[]}));
            actors.insert(id, json!({"scope":input.facts[id].scope}));
        }
        if !report.missing.is_empty() {
            session.missing = report.missing;
            return session.finish(None);
        }
        let mut batch = json!({"actors":actors,"cast":cast,"states":states,"request":{"ledger":input.ledger,"tick":snap.tick.checked_add(1).ok_or(InvalidRequest)?,"effects":input.histories.values().collect::<Vec<_>>(),"answers":[]}});
        let initial = hash(&json!([context, session.rolls]));
        let mut outcome = life.resolve(sub, policy, Some(spell), programs, decode(&batch)?)?;
        for id in ids {
            rules.interruption(sub, &snap, id, &outcome, &mut report)?
        }
        if !report.missing.is_empty() {
            session.missing = report.missing;
            return session.finish(None);
        }
        let mut ended = Set::new();
        let mut checks = Map::new();
        for (key, decision) in &report.maintenance {
            match decision["kind"].as_str() {
                Some("end") => {
                    ended.insert(key.clone());
                }
                Some("check") => {
                    checks.insert(key.clone(), decision.clone());
                }
                Some("protected" | "unchanged") => {}
                _ => return Err(InvalidArtifact),
            }
        }
        // Do not assume an ordering when a modifier depends on another pending holder.
        // Freeze terminal losses before accepting any maintenance reply.
        // A provider awaiting its own decision cannot silently win by map order.
        let terminal = ended.clone();
        let mut selections = Map::new();
        for key in checks.keys() {
            let id = &snap.effects[key].source;
            let selected = membership(&input.snapshot, &snap, id, &terminal)?;
            if !selected.unresolved.is_empty()
                || selected
                    .applies
                    .iter()
                    .any(|k| k != key && checks.contains_key(k))
            {
                session.missing.push(json!([id, "maintenance order"]));
                return session.finish(None);
            }
            selections.insert(key, selected);
        }
        let mut unresolved = false;
        for (key, decision) in &checks {
            let id = &snap.effects[key].source;
            let selected = &selections[key];
            let stage = json!(["maintenance", key, id]).to_string();
            let roll = Roll {
                stage: &stage,
                ability: decision["ability"].as_str().ok_or(InvalidRequest)?,
                base: 0,
                dc: decode(&decision["dc"])?,
                context: &initial,
            };
            let Some(answer) = session.ask(
                plan,
                id,
                roll,
                &input.facts[id],
                selected,
                &snap,
                &conditions[id],
                None,
            )?
            else {
                unresolved = true;
                continue;
            };
            if answer["success"] == false {
                ended.insert(key.clone());
            }
            if input.histories.contains_key(key) {
                let (token, _) = outcome["pending"]
                    .as_object()
                    .ok_or(InvalidRequest)?
                    .iter()
                    .find(|(_, p)| {
                        p["cast"] == *key
                            && p["actor"] == *id
                            && p["request"]["kind"] == "maintenance"
                    })
                    .ok_or(InvalidRequest)?;
                batch["request"]["answers"]
                    .as_array_mut()
                    .ok_or(InvalidRequest)?
                    .push(json!({"id":token,"answer":{"total":answer["total"]}}));
            }
        }
        if unresolved {
            return session.finish(None);
        }
        // Replay from the same private inputs, never from partially applied HP.
        loop {
            outcome = life.resolve(sub, policy, Some(spell), programs, decode(&batch)?)?;
            let holds = outcome["holds"].as_array().ok_or(InvalidRequest)?;
            if !holds.is_empty() {
                session.missing = holds.clone();
                return session.finish(None);
            }
            if outcome["settled"] == true {
                break;
            }
            let mut waiting = false;
            // Sibling requests must not change as their replies arrive.
            let wave = hash(&json!([
                initial,
                batch["request"]["answers"],
                session.rolls
            ]));
            for (token, prompt) in outcome["pending"].as_object().ok_or(InvalidRequest)? {
                let key = prompt["cast"].as_str().ok_or(InvalidRequest)?;
                let id = prompt["actor"].as_str().ok_or(InvalidRequest)?;
                let req = &prompt["request"];
                if req["kind"] != "repeat" {
                    return Err(InvalidRequest);
                }
                let Some(dc) = input.repeat_dc.get(key).filter(|d| **d > 0) else {
                    session.missing.push(json!([key, "repeat dc"]));
                    waiting = true;
                    continue;
                };
                let selected = membership(&input.snapshot, &snap, id, &ended)?;
                if !selected.unresolved.is_empty() {
                    session.missing.push(json!([id, "repeat order"]));
                    waiting = true;
                    continue;
                }
                let stage = json!(["repeat", key, id]).to_string();
                let prior = hash(&json!([wave, token]));
                let roll = Roll {
                    stage: &stage,
                    ability: req["ability"].as_str().ok_or(InvalidRequest)?,
                    base: 0,
                    dc: *dc,
                    context: &prior,
                };
                let mut labels = conditions[id].clone();
                let mut repeat = plan.clone();
                if req["advantage"] == true {
                    let source = outcome["effects"][key]["program"]
                        .as_str()
                        .ok_or(InvalidRequest)?
                        .to_string();
                    labels.insert(source.clone());
                    repeat.contributions.push(Contribution {
                        source: source.clone(),
                        kind: "condition".into(),
                        rule: source,
                        abilities: vec![],
                        op: "advantage".into(),
                        value: 0,
                    });
                }
                let Some(answer) = session.ask(
                    &repeat,
                    id,
                    roll,
                    &input.facts[id],
                    &selected,
                    &snap,
                    &labels,
                    None,
                )?
                else {
                    waiting = true;
                    continue;
                };
                batch["request"]["answers"]
                    .as_array_mut()
                    .ok_or(InvalidRequest)?
                    .push(json!({"id":token,"answer":{"success":answer["success"]}}));
            }
            if waiting {
                return session.finish(None);
            }
        }
        for (key, frame) in outcome["effects"].as_object().ok_or(InvalidRequest)? {
            if frame["frame"]["maintained"] == false {
                ended.insert(key.clone());
            }
        }
        let mut result = json!({"event":outcome,"ended":ended,"selection":chosen,"report":report});
        if outcome["settled"] == true {
            if let Some(term) = spell.delayed() {
                let basis = decode(&cast["level"])?;
                let id = cast["id"].as_str().ok_or(InvalidRequest)?;
                let mut due = Vec::new();
                for save in &saves {
                    if save["success"] == false {
                        due.push(delayed::arm(
                            term,
                            &basis,
                            delayed::Trigger::FailedSave,
                            id,
                            &input.caster,
                            save["target"].as_str().ok_or(InvalidRequest)?,
                            &cast["action"],
                        )?);
                    }
                }
                result["delayed"] = json!(due);
            }
            if let Some(term) = spell.failed_roll() {
                if saves.len() != 1 || !attacks::valid_roll(term, false) {
                    return Err(InvalidArtifact);
                }
                if saves[0]["success"] == false {
                    result["timed_effect"] = json!({"source":input.caster,"target":saves[0]["target"],"action":cast["action"],"change":term,"program":hash(term)});
                }
            }
            if let Some(markers) = spell.death_markers(&complete, &outcome)? {
                result["death_markers"] = markers;
            }
            let effects = spell.consequences(&complete)?;
            if !effects.is_empty() {
                result["consequences"] = Value::Array(effects);
            }
        }
        session.finish(Some(result))
    }
}

impl Compiled {
    /// Only the admitted batch can authorize a damage program.
    pub fn admit_damage(&self, action: &str, raw: &str) -> Result<crate::damage::Program> {
        let step = &self
            .routes
            .as_array()
            .ok_or(InvalidArtifact)?
            .iter()
            .find(|route| route["id"] == action)
            .ok_or(InvalidArtifact)?["steps"][0];
        crate::damage::admit_with_pins(raw, &[step["damage"].as_str().ok_or(InvalidArtifact)?])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suppressed_cast_returns_only_for_its_recipients() {
        let row = json!({"source":"s","concentration":true,"rule":"r","targets":["a","b"]});
        let mut newer = row.clone();
        newer["targets"] = json!(["a"]);
        let snap:Snapshot=decode(&json!({"schema":"test","world":"w","encounter":"e","revision":1,"record":"r","review":"r","ruleset":"x","tick":3,"actors":{},"effects":{"first":row,"second":newer}})).unwrap();
        let snapshot =
            json!({"spans":{"first":{"start":1,"potency":1},"second":{"start":2,"potency":1}}});
        let ending = Set::from(["second".to_owned()]);
        assert_eq!(
            membership(&snapshot, &snap, "a", &Set::new())
                .unwrap()
                .applies,
            ending
        );
        for id in ["a", "b"] {
            assert!(membership(&snapshot, &snap, id, &ending)
                .unwrap()
                .applies
                .contains("first"))
        }
        assert!(membership(&snapshot, &snap, "b", &Set::new())
            .unwrap()
            .applies
            .contains("first"));
    }
}
