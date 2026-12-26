//! Resolve acquisition against the pre-grant snapshot. The adapter omits
//! concentration replaced by this cast. Recipients never feed later saves.
use super::*;
use crate::action_factory::SaveFactory;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveFacts {
    #[serde(default)]
    immune: bool,
    creature_type: Option<String>,
    modifier: i32,
    advantage: bool,
    disadvantage: bool,
    effects: Vec<Instance>,
}

impl Attacks {
    pub fn roll_cast(&self, factory: &SaveFactory, mut input: Value) -> Result<Value> {
        let retry = input.get("boundary").is_some();
        let quote = if retry {
            let term = factory.recipient_term(&input["program"])?;
            let tick = &input["boundary"];
            if tick["event"] != "turn_end"
                || tick["decision"].as_str().is_none_or(str::is_empty)
                || input["targets"] != json!([tick["recipient"]])
                || input["slot"] != Value::Null
            {
                return Err(InvalidRequest);
            }
            json!({"terms":term,"count":1})
        } else {
            factory.quote(&input)?
        };
        if quote["status"] == "ask" || quote["status"] == "hold" {
            return Ok(quote);
        }
        let term = &quote["terms"];
        let recurring = term["op"] == "recurring_save";
        if term["op"] == "derived_ac" {
            if term["casting_time"] != "Bonus Action"
                || quote["count"] != 1
                || term["save"] != Value::Null
                || (input["confirmed"] == true && term["requires_willing"] != input["willing"])
            {
                return Err(InvalidRequest);
            }
        } else if recurring {
            if factory.recipient_term(&term["program"])? != term
                || term["concentration"] != true
                || term["save"].as_str().is_none()
            {
                return Err(InvalidArtifact);
            }
        } else if term["op"] != "grant_roll_die"
            || term["concentration"] != true
            || term["rolls"] != json!(["attack_roll", "saving_throw"])
            || !self.engine.plan.contributions.iter().any(|c| {
                c.kind == "effect"
                    && c.op == "die"
                    && input["action"] == c.source
                    && term["signed_die"] == c.value
            })
        {
            return Err(InvalidArtifact);
        }
        let eligible: Vec<String> = decode(&input["eligible"])?;
        let targets: Vec<String> = decode(&input["targets"])?;
        let confirmed: bool = decode(&input["confirmed"])?;
        let facts: Map<String, SaveFacts> = decode(&input["facts"])?;
        let answers: Vec<Value> = decode(&input["answers"].take())?;
        let limit: usize = decode(&quote["count"])?;
        if targets.len() > limit
            || targets.iter().collect::<Set<_>>().len() != targets.len()
            || targets
                .iter()
                .any(|id| id.is_empty() || !eligible.contains(id))
        {
            return Err(InvalidRequest);
        }
        if targets.is_empty() {
            if confirmed || !answers.is_empty() || !facts.is_empty() {
                return Err(InvalidRequest);
            }
            return Ok(
                json!({"status":"ask","request":hash(&input),"decision":{"kind":"targets","roll_grant":term,"count":limit,"eligible":eligible,"ability":term["save"]}}),
            );
        }
        let saves = !term["save"].is_null();
        if !confirmed || facts.len() != if saves { targets.len() } else { 0 } {
            return Err(InvalidRequest);
        }
        let mut session = Session {
            context: hash(&input),
            answers: answers.into_iter(),
            pending: None,
        };
        let mut recipients = vec![];
        let mut rolls = vec![];
        for target in &targets {
            if saves {
                let f = facts.get(target).ok_or(InvalidRequest)?;
                if recurring && !retry {
                    if term["creature_type"] != json!(f.creature_type) {
                        return Err(InvalidRequest);
                    }
                    if f.immune {
                        continue;
                    }
                } else if f.immune || f.creature_type.is_some() {
                    return Err(InvalidRequest);
                }
                let selected = select(&f.effects, None)?;
                if !selected.unresolved.is_empty() {
                    return Ok(json!({"status":"hold","reason":"overlap"}));
                }
                let mut sources = vec![];
                let mut flags = vec![];
                for (enabled, name) in
                    [(f.advantage, "advantage"), (f.disadvantage, "disadvantage")]
                {
                    if enabled {
                        flags.push(Contribution {
                            source: name.into(),
                            kind: "context".into(),
                            op: name.into(),
                            rule: name.into(),
                            abilities: vec![],
                            value: 0,
                        });
                    }
                }
                for c in &flags {
                    sources.push((c.source.as_str(), c))
                }
                for row in &f.effects {
                    let c = self
                        .engine
                        .plan
                        .contributions
                        .iter()
                        .find(|c| c.source == row.spell && c.kind == "effect" && c.op == "die")
                        .ok_or(InvalidRequest)?;
                    if selected.applies.contains(&row.id) {
                        sources.push((row.id.as_str(), c))
                    }
                }
                let dc: u32 = decode(&input["dc"])?;
                if !(1..=100).contains(&dc) || !(-100..=100).contains(&f.modifier) {
                    return Err(InvalidRequest);
                }
                let ability = term["save"].as_str().ok_or(InvalidArtifact)?;
                let context = session.context.clone();
                let roll = || Roll {
                    stage: "save",
                    ability,
                    base: f.modifier,
                    dc,
                    context: &context,
                };
                let mut ask = self.engine.plan.save(roll(), &sources, &mut Map::new())?;
                ask["kind"] = json!("save");
                ask["target"] = json!(target);
                let Some(mut reply) = session.ask(ask.clone())? else {
                    return session.pending();
                };
                if !reply.is_object() || reply.get("request").is_some() {
                    return Err(InvalidRequest);
                }
                reply["request"] = ask["request"].clone();
                let result = self.engine.plan.save(
                    roll(),
                    &sources,
                    &mut Map::from([("save".into(), decode(&reply)?)]),
                )?;
                rolls.push(json!({"target":target,"result":result}));
                if result["success"] == true {
                    continue;
                }
            }
            recipients.push(target);
        }
        if session.answers.next().is_some() {
            return Err(InvalidRequest);
        }
        if retry {
            if targets.len() != 1 || rolls.len() != 1 {
                return Err(InvalidRequest);
            }
            return Ok(
                json!({"status":"resolved","boundary":input["boundary"],"outcome":if recipients.is_empty(){"release_recipient"}else{"retain"},"roll":rolls[0],"program":term["program"]}),
            );
        }
        Ok(
            json!({"status":"proposal","receipt":session.context,"program":term["program"],"rounds":term["rounds"],"payment":quote["payment"],"recipients":recipients,"rolls":rolls}),
        )
    }
}
