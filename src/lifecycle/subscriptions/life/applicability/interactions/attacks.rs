//! Rebuild the private sequence from a reviewed snapshot on each reply.
use super::*;
use crate::action_factory::Session;

/// Bind the reviewed trigger to actual combatants. No damage or critical multiplier enters this decision.
fn hit_effect(
    spec: &Value,
    hit: bool,
    caster: &str,
    target: &str,
    action: &Value,
    immune: Option<bool>,
) -> Result<Option<Value>> {
    let Some(term) = spec.get("on_hit") else {
        return Ok(None);
    };
    if term["kind"] == "next_attack" {
        if !valid_roll(term, true)
            || spec["count"] != 1
            || action.as_str().is_none_or(str::is_empty)
        {
            return Err(InvalidArtifact);
        }
        return Ok(hit.then(||json!({"source":caster,"target":target,"action":action,"change":term,"program":hash(term)})));
    }
    if term["kind"] == "prevent" {
        if spec["delivery"] != "melee"
            || spec["count"] != 1
            || spec["price"] != 0
            || term.as_object().is_none_or(|v| v.len() != 3)
            || !matches!(
                (term["operation"].as_str(), term["expires"].as_str()),
                (Some("regain_hp"), Some("source_next_end"))
                    | (Some("opportunity_attack"), Some("target_next_start"))
            )
            || action.as_str().is_none_or(str::is_empty)
            || caster.is_empty()
            || target.is_empty()
        {
            return Err(InvalidArtifact);
        }
        return Ok(hit.then(||json!({"source":caster,"target":target,"action":action,"change":term,"program":hash(term)})));
    }
    if term["kind"] == "condition" {
        if term["until"] != "end_caster_next_turn"
            || term["prevents_condition"] != true
            || term["opposed_mode"] != "normal"
            || term["attack_roll_modifiers"] != json!(["outgoing_disadvantage"])
            || term["ability_check_modifiers"] != json!(["disadvantage"])
            || term["name"].as_str().is_none_or(str::is_empty)
            || action.as_str().is_none_or(str::is_empty)
        {
            return Err(InvalidArtifact);
        }
        let exempt = immune.ok_or(InvalidRequest)?;
        return Ok((hit && !exempt).then(||json!({"source":caster,"target":target,"action":action,"change":term,"program":hash(term)})));
    }
    if term.as_object().is_none_or(|o| o.len() != 4)
        || term["kind"] != "reduce_speed"
        || term["expires"] != "source_next_start"
        || term["include_special"] != true
        || !matches!(term["feet"].as_u64(), Some(1..=100))
        || action.as_str().is_none_or(str::is_empty)
    {
        return Err(InvalidArtifact);
    }
    Ok(hit.then(|| json!({"source":caster,"target":target,"action":action,"change":term})))
}

pub(crate) mod next_roll;
pub(super) use next_roll::valid_roll;
use settlement::Impact;

pub struct Attacks {
    engine: Engine,
    artifact: Value,
    pin: String,
}
impl Attacks {
    pub fn condition_by_digest(&self, program: &Value) -> Option<Value> {
        self.artifact["decision"]["routes"]
            .as_array()?
            .iter()
            .map(|route| &route["steps"][0]["on_hit"])
            .find(|term| term["kind"] == "condition" && *program == hash(term))
            .cloned()
    }
}
pub fn admit(raw: &str, engine: Engine) -> Result<Attacks> {
    let a = parsed_and_verified(raw, &include!("attacks.in"))?;
    if a.body["decision"]["interactions"] != engine.digest {
        return Err(InvalidArtifact);
    }
    Ok(Attacks {
        engine,
        artifact: a.body,
        pin: a.artifact_digest,
    })
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    snapshot: Value,
    expected: String,
    cast: String,
    ledger: Set<String>,
    ordered: bool,
    eligible: Map<String, Facts>,
    answers: Vec<Value>,
}
// External adjudication of spatial eligibility and net situational flags.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Facts {
    advantage: bool,
    disadvantage: bool,
    scope: Scope,
    condition_immune: Option<bool>,
}

fn hold(reason: &str) -> Value {
    json!({"status":"hold","reason":reason})
}
macro_rules! answered {
    ($s:ident,$q:expr) => {
        match $q? {
            Some(v) => v,
            None => return $s.pending(),
        }
    };
}

mod settlement;

fn active(snap: &Snapshot, interaction: &Value, id: &str) -> Result<Selection> {
    let mut rows = vec![];
    for (k, e) in &snap.effects {
        if !e.targets.iter().any(|x| x == id) {
            continue;
        }
        let span = &interaction["spans"][k];
        rows.push(Instance {
            id: k.clone(),
            spell: e.rule.clone().ok_or(InvalidRequest)?,
            start: decode(&span["start"])?,
            end: None,
            potency: decode(&span["potency"])?,
            cast_order: decode(&span["cast_order"])?,
        });
    }
    select(&rows, None)
}

struct Test<'a> {
    actor: &'a str,
    stage: &'a str,
    target: &'a str,
    index: usize,
    ability: &'a str,
    base: i32,
    dc: u32,
    flags: Option<(bool, bool)>,
}
impl Attacks {
    fn test(&self, s: &mut Session, snap: &Snapshot, x: &Value, t: Test) -> Result<Value> {
        let chosen = active(snap, x, t.actor)?;
        if !chosen.unresolved.is_empty() {
            return Ok(hold("overlap"));
        }
        let mut sources = vec![];
        let mut extra = vec![];
        if let Some((advantage, disadvantage)) = t.flags {
            for (flag, name) in [(advantage, "advantage"), (disadvantage, "disadvantage")] {
                if flag {
                    extra.push(Contribution {
                        source: name.into(),
                        kind: "context".into(),
                        op: name.into(),
                        rule: name.into(),
                        abilities: vec![],
                        value: 0,
                    });
                }
            }
        }
        for c in &extra {
            sources.push((c.source.as_str(), c));
        }
        for key in &chosen.applies {
            let effect = &snap.effects[key];
            for c in &self.engine.plan.contributions {
                if c.kind == "effect" && Some(&c.source) == effect.rule.as_ref() {
                    sources.push((key, c));
                }
            }
        }
        let context = s.context.clone();
        let roll = || Roll {
            stage: t.stage,
            ability: t.ability,
            base: t.base,
            dc: t.dc,
            context: &context,
        };
        let mut pending = self.engine.plan.save(roll(), &sources, &mut Map::new())?;
        if pending["forced"] == true {
            return Ok(pending);
        }
        pending["kind"] = json!(t.stage);
        pending["target"] = json!(t.target);
        pending["index"] = json!(t.index);
        pending["actor"] = json!(t.actor);
        let mut v = answered!(s, s.ask(pending.clone()));
        if !v.is_object() || v.get("request").is_some() {
            return Err(InvalidRequest);
        }
        v["request"] = pending["request"].clone();
        let a: Answer = decode(&v)?;
        self.engine
            .plan
            .save(roll(), &sources, &mut Map::from([(t.stage.into(), a)]))
    }

    pub fn evaluate(
        &self,
        life: &Life,
        sub: &Subscription,
        policy: &Policy,
        raw: Value,
    ) -> Result<Value> {
        self.evaluate_with_factory(life, sub, policy, raw, None)
    }
    pub fn evaluate_with_factory(
        &self,
        life: &Life,
        sub: &Subscription,
        policy: &Policy,
        mut raw: Value,
        factory: Option<&crate::action_factory::SaveFactory>,
    ) -> Result<Value> {
        let input: Input = decode(&raw)?;
        raw["answers"] = Value::Null;
        let mut s = Session {
            context: hash(&json!([self.pin, raw])),
            answers: input.answers.into_iter(),
            pending: None,
        };
        let x = &input.snapshot["interaction"];
        let review = &input.snapshot["review"];
        let grant = &review["grant"];
        let caster: String = decode(&review["actor"])?;
        let mut snap: Snapshot = decode(&x["base"])?;
        self.check_snapshot(life, sub, policy, &snap)?;
        let mut modifiers = next_roll::pending(self, factory, review, &snap)?;
        if let Some(inputs) = review.get("once") {
            next_roll::contextual(&mut modifiers, inputs, &caster, &snap)?;
        }
        let actor = snap.actors.get(&caster).ok_or(InvalidRequest)?;
        if hash(&input.snapshot) != input.expected
            || input.snapshot["schema"] != "combat_attacks_v1"
            || x["schema"] != "combat_interactions_v1"
            || review["snapshot"] != hash(x)
            || review["origin"] != actor.origin
            || actor.waiting
            || snap.ruleset != self.engine.selectors.ruleset
            || input.cast.trim().is_empty()
            || input.cast.len() > 128
            || input.ledger.contains(&input.cast)
        {
            return Err(InvalidRequest);
        }
        let Some(route) = self.artifact["decision"]["routes"]
            .as_array()
            .ok_or(InvalidArtifact)?
            .iter()
            .find(|r| r["id"] == grant["action"])
        else {
            return Ok(hold("action"));
        };
        let spec = &route["steps"][0];
        let signed: Map<String, i32> = decode(&spec["signed"])?;
        if spec["modes"] != self.engine.plan.modes
            || spec["opposed"] != self.engine.plan.opposed
            || signed.iter().any(|(key, n)| {
                !self
                    .engine
                    .plan
                    .contributions
                    .iter()
                    .any(|c| &c.source == key && c.op == "die" && c.value == *n)
            })
        {
            return Err(InvalidArtifact);
        }
        for e in snap.effects.values() {
            // A GM can explicitly attest an otherwise unmodeled maintained
            // effect has no contributions to this cast. Keep its owner and
            // interruption semantics without introducing any roll grants.
            let maintenance_only =
                e.targets.is_empty() && e.rule.as_deref() == Some("reviewed:maintenance-only");
            if !(maintenance_only || e.rule.as_ref().is_some_and(|k| signed.contains_key(k)))
                || !e.concentration
            {
                return Ok(hold("effect coverage"));
            }
        }
        if !actor.features_complete
            || actor.hp.unwrap_or_default() == 0
            || !actor.features.iter().all(|v| spec["feature"] == *v)
        {
            return Ok(hold("caster coverage"));
        }
        for id in input.eligible.keys().chain([&caster]) {
            let row = snap.actors.get(id).ok_or(InvalidRequest)?;
            if row.waiting || x["conditions"][id] != json!([]) {
                return Ok(hold("actor state"));
            }
        }
        let level: u32 = decode(&grant["level"])?;
        let class: u32 = decode(&grant["class_level"])?;
        let modifier: i32 = decode(&grant["modifier"])?;
        let proficiency: i32 = decode(&grant["proficiency"])?;
        if !(1..=20).contains(&level)
            || class == 0
            || class > level
            || !(-100..=100).contains(&modifier)
            || !(0..=100).contains(&proficiency)
        {
            return Err(InvalidRequest);
        }
        let bonus = modifier + proficiency;
        let tier: u32 = decode(&spec["level"])?;
        let feature: String = decode(&spec["feature"])?;
        let selected = actor.features.contains(&feature)
            && grant["selections"][&feature]
                .as_array()
                .is_some_and(|xs| xs.contains(&grant["action"]));
        if selected
            && (tier != 0
                || grant["source"] != spec["source"]
                || grant["ability"] != spec["ability"]
                || class < decode(&spec["minimum"])?)
        {
            return Ok(hold("feature prerequisites"));
        }
        if (!grant["printed_attack"].is_null() && grant["printed_attack"] != bonus)
            || (!grant["printed_damage_bonus"].is_null()
                && grant["printed_damage_bonus"] != if selected { modifier } else { 0 })
        {
            return Ok(hold("unverified bonus"));
        }
        let price: u32 = decode(&spec["price"])?;
        let (basis, payment) = if price == 0 {
            (damage::Level::Character(level), Value::Null)
        } else {
            if decode::<u32>(&grant["turn_spends"])? >= decode(&spec["limit"])? {
                return Ok(hold("turn limit"));
            }
            let pools: Map<String, u32> = decode(&grant["remaining"])?;
            let options: Vec<_> = (tier..=9)
                .filter(|n| pools.get(&n.to_string()).copied().unwrap_or_default() >= price)
                .map(|n| json!(n))
                .collect();
            if options.is_empty() {
                return Ok(hold("slots"));
            }
            let slot = answered!(s, s.choice("slot", &options));
            let n: u32 = decode(&slot)?;
            (
                damage::Level::Slot(n),
                json!({"slot":n,"remaining":pools[&n.to_string()]-price,"spent":price}),
            )
        };
        let growth: damage::Growth = decode(&spec["growth"])?;
        let mut count: u32 = decode(&spec["count"])?;
        let mut dice: u32 = decode(&spec["dice"])?;
        if spec["scale"] == "count" {
            count = growth.quantity(count, &basis)?
        } else {
            dice = growth.quantity(dice, &basis)?
        }
        if count > 1 && !input.ordered {
            return Ok(hold("attack order"));
        }
        if input.eligible.is_empty() {
            return Ok(hold("targets"));
        }
        let targets:Vec<String>=decode(&answered!(s,s.ask(json!({"kind":"targets","count":count,"eligible":input.eligible.keys().collect::<Vec<_>>()}))))?;
        if targets.len() != count as usize
            || targets.iter().any(|k| !input.eligible.contains_key(k))
        {
            return Err(InvalidRequest);
        }
        let kind: String = decode(&spec["kind"])?;
        let mut events = vec![];
        let mut ended = Set::new();
        for (i, id) in targets.iter().enumerate() {
            let row = &snap.actors[id];
            let Some(ac) = input.snapshot["ac"][id].as_u64() else {
                return Ok(hold("AC"));
            };
            let ac = if let Some(items) = review["armor_grants"].get(id) {
                let active: Vec<_> = items
                    .as_array()
                    .ok_or(InvalidRequest)?
                    .iter()
                    .filter(|g| !ended.contains(g["id"].as_str().unwrap_or("")))
                    .collect();
                let projection = factory
                    .ok_or(InvalidRequest)?
                    .armor(&json!({"recorded":ac,"grants":active}))?;
                projection["effective"].as_u64().ok_or(InvalidRequest)?
            } else {
                ac
            };
            let (Some(hp), Some(_)) = (row.hp, row.maximum) else {
                return Ok(hold("hp"));
            };
            if hp == 0 || snap.actors[&caster].hp == Some(0) {
                return Ok(hold("changed life state"));
            }
            let facts = &input.eligible[id];
            let mut flags = (facts.advantage, facts.disadvantage);
            let spent = next_roll::apply(&mut modifiers, &caster, id, &mut flags);
            let mut roll = self.test(
                &mut s,
                &snap,
                x,
                Test {
                    actor: &caster,
                    stage: "attack",
                    target: id,
                    index: i,
                    ability: "attack_roll",
                    base: bonus,
                    dc: decode(&json!(ac))?,
                    flags: Some(flags),
                },
            )?;
            if roll.get("status").is_some() {
                return Ok(roll);
            }
            let (hit, mut critical) = resolve_face(spec, &mut roll)?;
            if hit {
                if let Some(programs) = review["recipient_grants"].get(id) {
                    let distance: u32 = decode(&review["distance_ft"][id])?;
                    for program in programs.as_array().ok_or(InvalidRequest)? {
                        let term = factory.ok_or(InvalidRequest)?.recipient_term(program)?;
                        critical |=
                            distance <= decode::<u32>(&term["on_failure"]["critical_distance_ft"])?;
                    }
                }
            }
            let source = json!([input.cast, i]).to_string();
            let mut event =
                json!({"source":source,"target":id,"roll":roll,"hit":hit,"critical":critical});
            if !spent.is_empty() {
                event["consumed"] = json!(spent);
            }
            if let Some(effect) = hit_effect(
                spec,
                hit,
                &caster,
                id,
                &grant["action"],
                facts.condition_immune,
            )? {
                event["timed_effect"] = effect;
            }
            if hit {
                if let Some(term) = spec.get("delayed") {
                    event["delayed"] = delayed::arm(
                        term,
                        &basis,
                        delayed::Trigger::Hit { critical },
                        &input.cast,
                        &caster,
                        id,
                        &grant["action"],
                    )?;
                }
            } else if spec.get("miss").is_none() {
                events.push(event);
                continue;
            }
            let n = if critical {
                dice * decode::<u32>(&spec["critical"])?
            } else {
                dice
            };
            let sides: u32 = decode(&spec["sides"])?;
            let damage=answered!(s,s.ask(json!({"kind":"damage","target":id,"count":n,"sides":sides,"optional":if selected{Some(modifier)}else{None}})));
            if damage.as_object().is_none_or(|v| v.len() != 2) {
                return Err(InvalidRequest);
            }
            let faces: Vec<u32> = decode(&damage["faces"])?;
            let apply: bool = decode(&damage["apply"])?;
            if faces.len() != n as usize
                || faces.iter().any(|v| !(1..=sides).contains(v))
                || apply && !selected
            {
                return Err(InvalidRequest);
            }
            let amount =
                (faces.iter().sum::<u32>() as i32 + if apply { modifier } else { 0 }).max(0);
            let amount = if hit {
                amount
            } else {
                let miss = &spec["miss"];
                let divisor: i32 = decode(&miss["divisor"])?;
                if miss["kind"] != "floor" || divisor < 2 {
                    return Err(InvalidArtifact);
                }
                amount / divisor
            };
            let answer = self.impact(
                &mut s,
                &mut snap,
                &mut ended,
                Impact {
                    life,
                    sub,
                    policy,
                    x,
                    save_bonuses: &review["save_bonuses"],
                    actor: json!({"scope":facts.scope}),
                    source: &source,
                    id,
                    kind: &kind,
                    i,
                    amount,
                    critical,
                    event,
                },
            )?;
            if answer.get("status").is_some() {
                return Ok(answer);
            }
            let event = answer;
            events.push(event);
        }
        if s.answers.next().is_some() {
            return Err(InvalidRequest);
        }
        Ok(
            json!({"status":"proposal","cast":input.cast,"payment":payment,"events":events,"ended":ended,"artifact":self.pin,"snapshot":input.expected,"receipt":s.context}),
        )
    }
}

pub(crate) fn resolve_face(spec: &Value, roll: &mut Value) -> Result<(bool, bool)> {
    let face: u32 = decode(&roll["face"])?;
    let natural = spec["natural"]
        .as_array()
        .ok_or(InvalidArtifact)?
        .iter()
        .find(|n| n["natural_roll"] == face);
    let hit = natural.map_or(roll["success"] == true, |v| v["hits"] == true);
    roll["success"] = json!(hit);
    Ok((hit, natural.is_some_and(|v| v["critical"] == true)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bind_timed_change_only_to_hits() {
        let mut spec = json!({"on_hit":{"kind":"reduce_speed","feet":15,"include_special":true,"expires":"source_next_start"}});
        let bind = |s: &Value, hit| hit_effect(s, hit, "caster", "victim", &json!("opaque"), None);
        assert!(bind(&spec, false).unwrap().is_none());
        assert!(bind(&json!({}), true).unwrap().is_none());
        assert_eq!(
            bind(&spec, true).unwrap().unwrap(),
            json!({"source":"caster","target":"victim","action":"opaque","change":spec["on_hit"]})
        );
        spec["on_hit"]["expires"] = json!("target_next_start");
        assert!(bind(&spec, true).is_err());
    }

    #[test]
    fn prevention_needs_a_hit_and_a_supported_scope() {
        for (op, bound) in [
            ("regain_hp", "source_next_end"),
            ("opportunity_attack", "target_next_start"),
        ] {
            let mut spec = json!({"count":1,"price":0,"delivery":"melee","on_hit":{"kind":"prevent","operation":op,"expires":bound}});
            let bind =
                |s: &Value, hit| hit_effect(s, hit, "caster", "recipient", &json!("opaque"), None);
            assert_eq!(bind(&spec, false).unwrap(), None);
            let change = &spec["on_hit"];
            assert_eq!(
                bind(&spec, true).unwrap().unwrap(),
                json!({"source":"caster","target":"recipient","action":"opaque","change":change,"program":hash(change)})
            );
            spec["on_hit"]["expires"] = json!("now");
            assert!(bind(&spec, true).is_err());
            spec["on_hit"]["expires"] = json!(bound);
            spec["on_hit"]["operation"] = json!("reaction");
            assert!(bind(&spec, true).is_err());
        }
    }

    #[test]
    fn face_exceptions_override_modified_comparison() {
        let spec = json!({"natural":[{"natural_roll":1,"hits":false,"critical":false},{"natural_roll":20,"hits":true,"critical":true}]});
        for (face, success, hit, critical) in [
            (1, true, false, false),
            (20, false, true, true),
            (10, true, true, false),
            (11, false, false, false),
        ] {
            let mut roll = json!({"face":face,"success":success});
            assert_eq!(resolve_face(&spec, &mut roll).unwrap(), (hit, critical));
            assert_eq!(roll["success"], hit);
        }
    }
    #[test]
    fn scaling_is_independent_of_what_is_counted() {
        let growth = damage::Growth::Slot {
            base: 2,
            increment: 1,
        };
        assert!(growth.quantity(3, &damage::Level::Character(5)).is_err());
        assert!(growth.quantity(3, &damage::Level::Slot(1)).is_err());
        assert_eq!(growth.quantity(3, &damage::Level::Slot(3)).unwrap(), 4);
    }
}
mod grants;
