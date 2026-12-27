//! One recipient per offline occurrence. Suppression never deletes a cast.
pub mod attacks;
mod delayed;
pub mod multitarget;
#[cfg(feature = "controls")]
pub mod speed;
use super::*;

#[derive(Deserialize, Clone)]
struct Contribution {
    source: String,
    kind: String,
    rule: String,
    abilities: Vec<String>,
    op: String,
    value: i32,
}
#[derive(Deserialize, Clone)]
struct Composition {
    selectors: String,
    ability: String,
    authority: String,
    modes: Value,
    keep: Value,
    opposed: String,
    contributions: Vec<Contribution>,
    ranking: Value,
}
pub struct Engine {
    plan: Composition,
    digest: String,
    selectors: Applicability,
}
pub fn admit(raw: &str, selectors: Applicability) -> Result<Engine> {
    let a = parsed_and_verified(raw, &include!("interactions.in"))?;
    let step = &a.body["decision"]["routes"][0]["steps"][0];
    let plan: Composition = serde_json::from_value(step.clone()).map_err(|_| InvalidArtifact)?;
    if step["op"] != "compose_saves"
        || plan.selectors != selectors.digest
        || plan.ranking["same_spell_priority"] != json!(["potency", "recency"])
        || plan.ranking["same_spell_combines"] != false
        || plan.ranking["distinct_spell_effects_add"] != true
        || plan.ranking["incomparable_potency"] != "unresolved"
    {
        return Err(InvalidArtifact);
    }
    Ok(Engine {
        plan,
        digest: a.artifact_digest,
        selectors,
    })
}
#[derive(Deserialize)]
struct Instance {
    id: String,
    spell: String,
    start: Option<u64>,
    end: Option<u64>,
    potency: Option<u64>,
    cast_order: Option<u64>,
}
#[derive(Default, Serialize)]
struct Selection {
    applies: Set<String>,
    suppressed: Set<String>,
    unresolved: Set<String>,
    reasons: Map<String, String>,
}
fn winner(
    mut group: Vec<&Instance>,
) -> std::result::Result<(&Instance, &'static str), &'static str> {
    if group.len() == 1 {
        return Ok((group[0], "only"));
    }
    for (field, key) in ["potency", "recency", "cast_order"].into_iter().enumerate() {
        let rank = |i: &Instance| match field {
            0 => i.potency,
            1 => i.start,
            _ => i.cast_order,
        };
        let mut ranks = Set::new();
        for i in &group {
            if !ranks.insert(rank(i).ok_or(key)?) && field == 2 {
                return Err(key);
            }
        }
        group.retain(|i| rank(i).as_ref() == ranks.last());
        if group.len() == 1 {
            return Ok((group[0], key));
        }
    }
    Err("cast_order")
}
fn select(rows: &[Instance], time: Option<u64>) -> Result<Selection> {
    let mut seen = Set::new();
    let mut groups: Map<&str, Vec<&Instance>> = Map::new();
    for i in rows {
        if i.id.is_empty() || i.spell.is_empty() || !seen.insert(&i.id) {
            return Err(InvalidRequest);
        }
        if let Some(t) = time {
            let start = i.start.ok_or(InvalidRequest)?;
            let end = i.end.ok_or(InvalidRequest)?;
            if end <= start {
                return Err(InvalidRequest);
            }
            if t < start || t >= end {
                continue;
            }
        }
        groups.entry(&i.spell).or_default().push(i);
    }
    let mut selection = Selection::default();
    for (spell, group) in groups {
        let reason = match winner(group.clone()) {
            Ok((chosen, reason)) => {
                selection.applies.insert(chosen.id.clone());
                for other in group {
                    if other.id != chosen.id {
                        selection.suppressed.insert(other.id.clone());
                    }
                }
                reason
            }
            Err(reason) => {
                selection.unresolved.insert(spell.into());
                reason
            }
        };
        selection.reasons.insert(spell.into(), reason.into());
    }
    Ok(selection)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    request: String,
    d20: Vec<i32>,
    dice: Map<String, i32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    snapshot: Value,
    expected: String,
    caster: String,
    target: String,
    cast: Value,
    scope: String,
    dc: u32,
    base: i32,
    maintenance_base: i32,
    answers: Map<String, Answer>,
}
fn hash(v: &Value) -> String {
    hex_sha256(v.to_string().as_bytes())
}
fn decode<T: serde::de::DeserializeOwned>(v: &Value) -> Result<T> {
    serde_json::from_value(v.clone()).map_err(|_| InvalidRequest)
}
struct Roll<'a> {
    stage: &'a str,
    ability: &'a str,
    base: i32,
    dc: u32,
    context: &'a str,
}
impl Composition {
    fn save(
        &self,
        roll: Roll,
        sources: &[(&str, &Contribution)],
        answers: &mut Map<String, Answer>,
    ) -> Result<Value> {
        let Roll {
            stage,
            ability,
            base,
            dc,
            context,
        } = roll;
        let mut bonus = i64::from(base);
        let mut dice = Map::new();
        let mut flags = Set::new();
        let mut trace = vec![];
        for &(id, c) in sources {
            let applies = c.abilities.is_empty() || c.abilities.iter().any(|a| a == ability);
            trace.push(json!({"id":id,"rule":c.rule,"applies":applies,"op":c.op,"value":c.value}));
            if !applies {
                continue;
            }
            match c.op.as_str() {
                "die" => {
                    if dice.insert(id, c.value).is_some() {
                        return Err(InvalidRequest);
                    }
                }
                "offset" => bonus += i64::from(c.value),
                "fail" | "advantage" | "disadvantage" => {
                    flags.insert(c.op.as_str());
                }
                _ => return Err(InvalidArtifact),
            }
        }
        if flags.contains("fail") {
            if answers.contains_key(stage) {
                return Err(InvalidRequest);
            }
            return Ok(json!({"success":false,"forced":true,"trace":trace,"ability":ability}));
        }
        let mode = roll_mode(
            flags.contains("advantage"),
            flags.contains("disadvantage"),
            &self.opposed,
        );
        let count: usize = decode(&self.modes[mode]["dice_count"])?;
        let mut plan = json!({"stage":stage,"ability":ability,"dc":dc,"mode":mode,"count":count,"dice":dice,"bonus":bonus,"trace":trace});
        let request = hash(&json!([context, plan]));
        plan["request"] = json!(request);
        let Some(a) = answers.remove(stage) else {
            return Ok(plan);
        };
        if request != a.request
            || a.d20.len() != count
            || a.d20.iter().any(|n| !(1..=20).contains(n))
            || a.dice.len() != dice.len()
        {
            return Err(InvalidRequest);
        }
        let face = match self.keep[mode].as_str() {
            Some("highest") => a.d20.iter().max(),
            Some("lowest") => a.d20.iter().min(),
            Some("single") => a.d20.first(),
            _ => return Err(InvalidArtifact),
        }
        .ok_or(InvalidRequest)?;
        let mut total = i64::from(*face) + bonus;
        for (key, sides) in dice {
            let n = *a.dice.get(key).ok_or(InvalidRequest)?;
            if !(1..=sides.abs()).contains(&n) {
                return Err(InvalidRequest);
            }
            total += i64::from(n * sides.signum());
        }
        if stage == "attack" {
            plan["face"] = json!(face);
        }
        plan["total"] = json!(total);
        plan["success"] = json!(total >= i64::from(dc));
        Ok(plan)
    }
}

impl Engine {
    pub fn evaluate(
        &self,
        life: &Life,
        sub: &Subscription,
        policy: &Policy,
        spell: &damage::Program,
        mut raw: Value,
    ) -> Result<Value> {
        if let Some(time) = raw.get("time") {
            let rows: Vec<Instance> = decode(&raw["effects"])?;
            return Ok(json!(select(&rows, Some(decode(time)?))?));
        }
        let mut input: Input = decode(&raw)?;
        raw["answers"] = Value::Null;
        let context = hash(&json!([self.digest, raw]));
        let snapshot = &input.snapshot;
        let target = &input.target;
        if hash(snapshot) != input.expected
            || snapshot["schema"] != "combat_interactions_v1"
            || input.cast.get("saves").is_some()
            || input.cast.get("targets").is_some()
            || input.dc == 0
        {
            return Err(InvalidRequest);
        }
        let mut base = snapshot["base"].clone();
        let snap: Snapshot = decode(&base)?;
        let conditions: Set<String> = decode(&snapshot["conditions"][target])?;
        let spans = snapshot["spans"].as_object().ok_or(InvalidRequest)?;
        if spans.len() != snap.effects.len()
            || !snap.actors.contains_key(target)
            || !snap.actors.contains_key(&input.caster)
        {
            return Err(InvalidRequest);
        }
        // Validate the occurrence before issuing even the first roll request.
        if !input.cast.is_object()
            || snap.ruleset != self.selectors.ruleset
            || snap.actors[target].waiting
            || snap.actors[&input.caster].waiting
            || spell.digest != self.selectors.plan.pins["damage"]
        {
            return Err(InvalidRequest);
        }
        input.cast["targets"] = json!([target]);
        input.cast["saves"] = json!([{"target":target,"success":false}]);
        spell.resolve(decode(&input.cast)?, &mut Set::new())?;
        let hold = |kind: &str, id: &str| {
            if !input.answers.is_empty() {
                return Err(InvalidRequest);
            }
            Ok(json!({"missing":kind,"id":id}))
        };
        let known = |kind: &str, id: &str| {
            self.plan
                .contributions
                .iter()
                .any(|c| c.kind == kind && c.source == id)
        };
        for id in &conditions {
            if !known("condition", id) {
                return hold("condition coverage", id);
            }
        }
        let mut candidates = vec![];
        for (id, e) in &snap.effects {
            let span = spans.get(id).ok_or(InvalidRequest)?;
            if !e.targets.contains(target) {
                continue;
            }
            let Some(rule) = &e.rule else {
                return hold("effect identity", id);
            };
            let defense = self.selectors.plan.selectors.iter().any(|s| {
                s.source == "effect"
                    && s.tests
                        .iter()
                        .any(|(op, key, v)| op == "eq" && key == "action" && v == rule)
            });
            if !defense && !known("effect", rule) {
                return hold("effect coverage", id);
            }
            candidates.push(Instance {
                id: id.clone(),
                spell: rule.clone(),
                start: decode(&span["start"])?,
                end: None,
                potency: decode(&span["potency"])?,
                cast_order: decode(&span["cast_order"])?,
            });
        }
        let selection = select(&candidates, None)?;
        let mut result =
            json!({"selection":selection,"artifact":self.digest,"snapshot":input.expected});
        if !selection.unresolved.is_empty() {
            if !input.answers.is_empty() {
                return Err(InvalidRequest);
            }
            for spell in &selection.unresolved {
                result["missing"][spell] = json!(selection.reasons[spell]);
            }
            if selection.reasons.values().any(|r| r == "cast_order") {
                result["authority"] = json!(self.plan.authority)
            }
            return Ok(result);
        }
        for key in &selection.suppressed {
            base["effects"][key]["targets"] = json!(snap.effects[key]
                .targets
                .iter()
                .filter(|id| *id != target)
                .collect::<Vec<_>>());
        }
        let mut sources = vec![];
        for c in &self.plan.contributions {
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
        let save = self.plan.save(
            Roll {
                stage: "initial",
                ability: &self.plan.ability,
                dc: input.dc,
                base: input.base,
                context: &context,
            },
            &sources,
            &mut input.answers,
        )?;
        result["initial"] = save;
        if let Some(success) = result["initial"]["success"].as_bool() {
            input.cast["saves"] = json!([{"target":target,"success":success}]);
            let trial = decode(
                &json!({"snapshot":base,"expected":hash(&base),"caster":input.caster,"cast":input.cast,"scopes":{(target):input.scope},"ledger":[]}),
            )?;
            let resolved = self.selectors.evaluate(life, sub, policy, spell, trial)?;
            let mut pending = false;
            for (key, decision) in resolved["report"]["maintenance"]
                .as_object()
                .ok_or(InvalidRequest)?
            {
                if decision["kind"] != "check" {
                    continue;
                }
                let next = hash(&json!([context, key, result["initial"], decision]));
                let check = self.plan.save(
                    Roll {
                        stage: "maintenance",
                        ability: decision["ability"].as_str().ok_or(InvalidRequest)?,
                        dc: decode(&decision["dc"])?,
                        base: input.maintenance_base,
                        context: &next,
                    },
                    &sources,
                    &mut input.answers,
                )?;
                match check["success"].as_bool() {
                    Some(ok) => {
                        result["maintenance"] =
                            json!({"id":key,"kind":if ok{"maintained"}else{"end"}})
                    }
                    None => pending = true,
                }
                result["check"] = check;
            }
            if !pending {
                result["resolution"] = resolved
            }
        }
        if !input.answers.is_empty() {
            return Err(InvalidRequest);
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn suppression_does_not_mutate_lifetime() {
        let rows: Vec<Instance> = decode(&json!([
            {"id":"a","spell":"x","start":1,"end":8,"potency":1},
            {"id":"b","spell":"x","start":2,"end":5,"potency":1}
        ]))
        .unwrap();
        assert!(select(&rows, Some(4)).unwrap().suppressed.contains("a"));
        assert!(select(&rows, Some(5)).unwrap().applies.contains("a"));
    }
    #[test]
    fn no_implicit_recency() {
        let rows: Vec<Instance> = decode(&json!([
            {"id":"a","spell":"x","potency":1},
            {"id":"b","spell":"x","potency":1,"start":0}
        ]))
        .unwrap();
        assert_eq!(select(&rows, None).unwrap().reasons["x"], "recency");
    }
}

pub(crate) fn roll_mode(advantage: bool, disadvantage: bool, opposed: &str) -> &str {
    match (advantage, disadvantage) {
        (true, true) => opposed,
        (true, false) => "advantage",
        (false, true) => "disadvantage",
        _ => "normal",
    }
}
