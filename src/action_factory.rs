//! Stateless interaction construction. All facts are supplied by a trusted
//! occurrence adapter. Answers may only fill the exact pending decision.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const PINS: [&str; 2] = include!("action_factory.in");

fn digest(v: &Value) -> String {
    hex_sha256(v.to_string().as_bytes())
}
fn text(v: &Value) -> Result<&str, EvaluationError> {
    v.as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or(InvalidRequest)
}
fn number(v: &Value) -> Result<u64, EvaluationError> {
    v.as_u64().ok_or(InvalidRequest)
}
fn hold(reason: &str) -> Value {
    json!({"status":"hold","reason":reason})
}

pub(crate) struct Session {
    pub(crate) context: String,
    pub(crate) answers: std::vec::IntoIter<Value>,
    pub(crate) pending: Option<Value>,
}
impl Session {
    pub(crate) fn ask(&mut self, question: Value) -> Result<Option<Value>, EvaluationError> {
        let id = digest(&json!([self.context, question]));
        let Some(answer) = self.answers.next() else {
            self.pending = Some(json!({"status":"ask","request":id,"decision":question}));
            return Ok(None);
        };
        if answer["request"] != id || answer.get("value").is_none() {
            return Err(InvalidRequest);
        }
        self.context = digest(&json!([id, answer["value"]]));
        Ok(Some(answer["value"].clone()))
    }
    pub(crate) fn choice(
        &mut self,
        kind: &str,
        options: &[Value],
    ) -> Result<Option<Value>, EvaluationError> {
        if let [only] = options {
            return Ok(Some(only.clone()));
        }
        let Some(value) = self.ask(json!({"kind":kind,"options":options}))? else {
            return Ok(None);
        };
        if !options.contains(&value) {
            return Err(InvalidRequest);
        }
        Ok(Some(value))
    }
    pub(crate) fn pending(&mut self) -> Result<Value, EvaluationError> {
        self.pending.take().ok_or(InvalidRequest)
    }
}

// Use the same grant program to test each permitted payment separately.
// Zeroing the other counter never creates stock or bypasses a guard.
fn player_options(
    program: &ValidatedRule,
    source: &Value,
) -> Result<BTreeMap<String, Vec<Value>>, EvaluationError> {
    let profile = &source["profile"];
    if profile["actor"] != source["actor"]
        || profile["action"] != source["action"]
        || profile["casting_gates"] != true
    {
        return Err(InvalidRequest);
    }
    let mut options: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    let run = |facts: &Value| {
        evaluate(
            program,
            &json!({"ruleset_id":source["edition"],"facts":facts}),
        )
    };
    let base = run(profile)?;
    for option in base["options"].as_array().ok_or(InvalidArtifact)? {
        let grant = text(&option["grant"])?;
        for (cost, other) in [("free", "slots"), ("slots", "free")] {
            let mut probe = profile.clone();
            probe["selected"] = json!(grant);
            probe[other] = json!(0);
            let actual = run(&probe)?;
            if matches!(actual["status"].as_str(), Some("request" | "no_request")) {
                options
                    .entry(grant.into())
                    .or_default()
                    .push(json!({"resource":cost,"dc":option["dc"],"remaining":profile[cost]}));
            }
        }
    }
    Ok(options)
}

fn options(source: &Value, state: &Value, spec: &Value) -> Result<Vec<Value>, EvaluationError> {
    let dc = &source["dc"];
    let level = number(&spec["level"])?;
    if source["level"] != level || number(dc)? == 0 {
        return Err(InvalidRequest);
    }
    match text(&source["usage"])? {
        "at_will" => Ok(vec![json!({"resource":"at_will","dc":dc,"level":level})]),
        "spell_slots" if level > 0 => funded_slots(source, state, spec),
        _ => Ok(vec![]),
    }
}

pub(crate) fn funded_slots(
    source: &Value,
    state: &Value,
    spec: &Value,
) -> Result<Vec<Value>, EvaluationError> {
    let dc = &source["dc"];
    let level = number(&spec["level"])?;
    if number(&state["turn_spends"])? >= number(&spec["turn_limit"])? {
        return Ok(vec![]);
    }
    let mut choices = vec![];
    for (key, cap) in source["pools"].as_object().ok_or(InvalidRequest)? {
        let tier = key.parse::<u64>().map_err(|_| InvalidRequest)?;
        if !state["authorized_pools"]
            .as_array()
            .ok_or(InvalidRequest)?
            .contains(&json!(key))
        {
            continue;
        }
        if tier < level {
            continue;
        }
        let left = number(&state["remaining"][key])?;
        if left > number(cap)? || key != &tier.to_string() {
            return Err(InvalidRequest);
        }
        if (level..=9).contains(&tier) && left >= number(&spec["price"])? {
            choices.push(json!({"resource":"slots","dc":dc,"level":tier,"remaining":left}))
        }
    }
    Ok(choices)
}

pub fn construct(catalog: &str, lifecycle: &str, mut raw: Value) -> Result<Value, EvaluationError> {
    let rule = parsed_and_verified(catalog, &PINS)?;
    let program = parsed_and_verified(lifecycle, &include!("lifecycle.in"))?;
    let replies = raw
        .as_object_mut()
        .ok_or(InvalidRequest)?
        .remove("answers")
        .ok_or(InvalidRequest)?;
    let mut session = Session {
        context: digest(&json!([rule.artifact_digest, raw])),
        answers: serde_json::from_value::<Vec<Value>>(replies)
            .map_err(|_| InvalidRequest)?
            .into_iter(),
        pending: None,
    };
    let result = advance(&rule, &program, &raw, &mut session)?;
    if session.answers.next().is_some() {
        return Err(InvalidRequest);
    }
    Ok(result)
}

fn advance(
    rule: &ValidatedRule,
    program: &ValidatedRule,
    raw: &Value,
    s: &mut Session,
) -> Result<Value, EvaluationError> {
    let src = &raw["source"];
    let state = &raw["combat"];
    if digest(src) != raw["expected"]
        || text(&src["pin"])?.len() != 64
        || number(&src["revision"])? == 0
        || number(&state["revision"])? == 0
    {
        return Err(InvalidRequest);
    }
    let actor = text(&src["actor"])?;
    let occurrence = text(&src["occurrence"])?;
    let cast = text(&state["event"])?;
    if src["edition"] != rule.body["ruleset_id"] {
        return Ok(hold("source edition"));
    }
    let key = text(&src["action"])?;
    let Some(route) = rule.body["decision"]["routes"]
        .as_array()
        .ok_or(InvalidArtifact)?
        .iter()
        .find(|r| r["id"] == key)
    else {
        return Ok(hold("unbound action"));
    };
    let spec = &route["steps"][0];
    let mut grant = json!(occurrence);
    let payments = match text(&src["kind"])? {
        "player" if spec["program"] == program.artifact_digest => {
            let sources = player_options(program, src)?;
            if sources.is_empty() {
                return Ok(hold("no qualified grant or payment"));
            }
            let grants: Vec<_> = sources.keys().map(|k| json!(k)).collect();
            let Some(pick) = s.choice("grant", &grants)? else {
                return s.pending();
            };
            grant = pick;
            sources[text(&grant)?].clone()
        }
        "monster" => {
            if src["dc"].is_null() {
                return Ok(hold("missing save DC"));
            }
            if spec["level"] == 0 && state["scaling_level"].is_null() {
                return Ok(hold("missing scaling level"));
            }
            let mut current = state.clone();
            if src["usage"] == "spell_slots" {
                let Some(pools) = state["authorized_pools"].as_array() else {
                    return Ok(hold("unverified slot access"));
                };
                if state["turn_spends"].is_null() {
                    return Ok(hold("missing turn spend"));
                }
                if number(&state["turn_spends"])? >= number(&spec["turn_limit"])? {
                    return Ok(hold("slot limit"));
                }
                let mut missing = BTreeMap::new();
                for pool in pools {
                    let key = text(pool)?;
                    let capacity = number(&src["pools"][key])?;
                    if key.parse::<u64>().map_err(|_| InvalidRequest)? < number(&spec["level"])? {
                        continue;
                    }
                    if state["remaining"][key].is_null() {
                        missing.insert(key, capacity);
                    }
                }
                if !missing.is_empty() {
                    let Some(values) = s.ask(json!({"kind":"remaining","capacities":missing}))?
                    else {
                        return s.pending();
                    };
                    if values
                        .as_object()
                        .ok_or(InvalidRequest)?
                        .keys()
                        .map(String::as_str)
                        .ne(missing.keys().copied())
                    {
                        return Err(InvalidRequest);
                    }
                    if current["remaining"].is_null() {
                        current["remaining"] = json!({})
                    }
                    for key in missing.keys() {
                        current["remaining"]
                            .as_object_mut()
                            .ok_or(InvalidRequest)?
                            .insert((*key).into(), values[*key].clone());
                    }
                }
            }
            options(src, &current, spec)?
        }
        _ => return Ok(hold("unqualified grant")),
    };
    if payments.is_empty() {
        return Ok(hold("no usable payment"));
    }
    let Some(mut payment) = s.choice("payment", &payments)? else {
        return s.pending();
    };
    if payment.get("level").is_none() {
        payment["level"] = spec["level"].clone();
    }
    let mut result = json!({"actor":actor,"occurrence":occurrence,"grant":grant,"payment":payment,"action":key,"program":spec["program"],"ability":spec["ability"],"dc":payment["dc"],"event":cast,"edition":src["edition"],"catalog":rule.artifact_digest});
    if spec["concentration"] == true && !state["maintained"].is_null() {
        let prior = text(&state["maintained"])?;
        let Some(choice) = s.ask(json!({"kind":"replace_concentration","cast":prior}))? else {
            return s.pending();
        };
        if !choice.as_bool().ok_or(InvalidRequest)? {
            return Ok(json!({"status":"cancelled"}));
        }
        result["replace"] = json!(prior)
    }
    let roster: Vec<String> =
        serde_json::from_value(state["eligible"].clone()).map_err(|_| InvalidRequest)?;
    if roster.is_empty() {
        return Ok(hold("no eligible recipients"));
    }
    if roster.iter().collect::<BTreeSet<_>>().len() != roster.len()
        || roster.iter().any(|k| k.trim().is_empty())
    {
        return Err(InvalidRequest);
    }
    let Some(answer) =
        s.ask(json!({"kind":spec["target"],"eligible":roster,"radius":spec["radius"]}))?
    else {
        return s.pending();
    };
    let mut targets: Vec<String> = serde_json::from_value(answer).map_err(|_| InvalidRequest)?;
    targets.sort();
    if targets.is_empty()
        || targets.windows(2).any(|p| p[0] == p[1])
        || targets.iter().any(|k| !roster.contains(k))
        || (spec["target"] == "single" && targets.len() != 1)
    {
        return Err(InvalidRequest);
    }
    result["targets"] = json!(targets);
    match text(&spec["op"])? {
        "save_damage" => {
            let level = if spec["level"] == 0 {
                json!({"character":state["scaling_level"]})
            } else {
                json!({"slot":payment["level"]})
            };
            let (count, sides) = damage::pool(&spec["damage"], &level)?;
            let Some(faces)=s.ask(json!({"kind":"shared_damage","count":count,"sides":sides,"type":spec["damage"]["damage_type"]}))? else{return s.pending()};
            let dice = faces.as_array().ok_or(InvalidRequest)?;
            if dice.len() != count as usize
                || dice
                    .iter()
                    .any(|n| n.as_u64().is_none_or(|v| v == 0 || v > u64::from(sides)))
            {
                return Err(InvalidRequest);
            }
            result["cast"] = json!({"id":cast,"action":key,"ruleset":src["edition"],"level":level,"faces":faces});
            result["batch"] = rule.body["decision"]["batch"].clone();
            result["status"] = json!("resolve_batch");
        }
        "lifecycle" => {
            if spec["program"] != program.artifact_digest {
                return Err(InvalidArtifact);
            }
            let mut saves = vec![];
            let mut automatic = vec![];
            for id in &targets {
                let traits = &state["traits"][id];
                let mut auto = false;
                for exception in spec["exceptions"].as_array().ok_or(InvalidArtifact)? {
                    for flag in exception["any"].as_array().ok_or(InvalidArtifact)? {
                        let Some(value) = traits[text(flag)?].as_bool() else {
                            return Ok(hold("missing target trait"));
                        };
                        auto |= value;
                    }
                }
                if auto {
                    automatic.push(id)
                } else {
                    saves.push(id)
                }
            }
            result["automatic"] = json!(automatic);
            result["saves"] = json!(saves);
            let totals = if saves.is_empty() {
                json!({})
            } else {
                let Some(values)=s.ask(json!({"kind":"save_totals","targets":saves,"ability":spec["ability"],"dc":payment["dc"]}))? else{return s.pending()};
                if values.as_object().ok_or(InvalidRequest)?.len() != saves.len() {
                    return Err(InvalidRequest);
                }
                values
            };
            let mut events = vec![];
            let mut members = BTreeMap::new();
            for (i, id) in targets.iter().enumerate() {
                let traits = &state["traits"][id];
                let mut event = json!({"target":id,"traits":traits,"kind":"enter","tick":i+1});
                if !automatic.contains(&id) {
                    let total = totals[id].as_i64().ok_or(InvalidRequest)?;
                    event["result"] =
                        json!(if total >= payment["dc"].as_i64().ok_or(InvalidRequest)? {
                            "success"
                        } else {
                            "failure"
                        });
                }
                members.insert(id, Vec::<String>::new());
                events.push(event);
            }
            result["encounter"] = json!({"cast":cast,"owner":actor,"ruleset":src["edition"],"action":key,"targets":members,"events":events});
            result["status"] = json!("resolve_entry");
        }
        _ => return Err(InvalidArtifact),
    }
    if rule.artifact_digest == PINS[1] {
        result["status"] = json!("control_only");
    }
    result["context"] = json!(s.context);
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn an_available_pool_is_not_necessarily_authorized() {
        let src = json!({"usage":"spell_slots","level":2,"dc":14,"pools":{"1":1,"2":1,"3":1}});
        let spec = json!({"level":2,"turn_limit":1,"price":1});
        let mut state =
            json!({"turn_spends":0,"authorized_pools":["1","2"],"remaining":{"2":1,"3":1}});
        let available = options(&src, &state, &spec).unwrap();
        assert_eq!(available.len(), 1);
        assert_eq!(available[0]["level"], 2);
        state["turn_spends"] = json!(1);
        assert!(options(&src, &state, &spec).unwrap().is_empty());
    }
    #[test]
    fn a_sole_choice_needs_no_reply() {
        let mut s = Session {
            context: "ctx".into(),
            answers: vec![].into_iter(),
            pending: None,
        };
        assert_eq!(
            s.choice("source", &[json!("one")]).unwrap(),
            Some(json!("one"))
        );
        assert!(s.pending.is_none());
    }
}

/// Release-only admission. Synthetic identity controls are never data sources.
pub struct SaveFactory(ValidatedRule);
impl SaveFactory {
    pub fn admit(raw: &str) -> Result<Self, EvaluationError> {
        parsed_and_verified(
            raw,
            &[
                PINS[0],
                include_str!("recipient.pin").trim(),
                include_str!("derived.pin").trim(),
                "3bf1dcaad147f151557dd99143b4274b8fb81967f5e2082d261fc7e4a2f40461",
                "281fa8fb9ce6319e6fa0775b77ccb0d826707642cfffccd71e7d559b83ab0801",
                "0b8387a4c0065b41614b81c4cbe00ece834aad74473a055d2527c5a9c52874c1",
                "2ffde6be8a993f510c8c571ebd94f684ce39ffcc9178f9db7290e44df876c655",
            ],
        )
        .map(Self)
    }
    pub(crate) fn failed_roll(&self, action: &str) -> Option<&Value> {
        self.0.body["decision"]["routes"]
            .as_array()?
            .iter()
            .find(|r| r["id"] == action)?["steps"][0]["damage"]
            .get("on_failure")
    }
    pub(crate) fn batch_pin(&self) -> Result<&str, EvaluationError> {
        text(&self.0.body["decision"]["batch"])
    }

    /// Pure quote over a server-bound grant. No mutation or authorization.
    pub fn quote(&self, input: &Value) -> Result<Value, EvaluationError> {
        let key = text(&input["action"])?;
        let route = self.0.body["decision"]["routes"]
            .as_array()
            .ok_or(InvalidArtifact)?
            .iter()
            .find(|r| r["id"] == key)
            .ok_or(InvalidRequest)?;
        let step = &route["steps"][0];
        if step["op"] == "end_conditions"
            || step["op"] == "restore_hp"
            || step["op"] == "grant_temporary_hp"
            || step["op"] == "timed_touch"
            || step["op"] == "grant_roll_die"
            || step["op"] == "recurring_save"
            || step["op"] == "derived_ac"
        {
            return quote(step, input);
        }
        if step["op"] != "save_damage" && step["op"] != "save_condition" {
            return Err(InvalidRequest);
        }
        save_quote(step, input)
    }
}

fn save_quote(spec: &Value, input: &Value) -> Result<Value, EvaluationError> {
    if spec["price"] != 0 && number(&input["dc"])? == 0 {
        return Err(InvalidRequest);
    }
    quote(spec, input)
}

mod cleanse;
mod condition;
mod derived;
mod restoration;
mod sight;
pub(crate) mod temporary;
mod timed;

fn quote(spec: &Value, input: &Value) -> Result<Value, EvaluationError> {
    let price = number(&spec["price"])?;
    let slot = &input["slot"];
    let (level, payment) = if price == 0 {
        if !slot.is_null() || spec["level"] != 0 {
            return Err(InvalidRequest);
        }
        (json!({"character":number(&input["level"])?}), Value::Null)
    } else {
        if number(&input["turn_spends"])? >= number(&spec["turn_limit"])? {
            return Ok(hold("turn limit"));
        }
        let src = json!({"usage":"spell_slots","dc":input["dc"],"level":spec["level"],"pools":input["caps"]});
        let mut state = input.clone();
        state["authorized_pools"] = json!(input["remaining"]
            .as_object()
            .ok_or(InvalidRequest)?
            .keys()
            .collect::<Vec<_>>());
        let available = funded_slots(&src, &state, spec)?;
        if available.is_empty() {
            return Ok(hold("slots"));
        }
        if slot.is_null() {
            let levels = available.iter().map(|v| &v["level"]).collect::<Vec<_>>();
            return Ok(
                json!({"status":"ask","request":digest(input),"decision":{"kind":"slot","options":levels}}),
            );
        }
        let chosen = available
            .iter()
            .find(|v| v["level"] == *slot)
            .ok_or(InvalidRequest)?;
        (
            json!({"slot":slot}),
            json!({"slot":slot,"spent":price,"remaining":number(&chosen["remaining"])?-price}),
        )
    };
    if spec["op"] == "derived_ac"
        || spec["op"] == "grant_roll_die"
        || spec["op"] == "recurring_save"
    {
        let count = number(&spec["base_targets"])?
            + (number(slot)? - number(&spec["level"])?) * number(&spec["extra_targets_per_slot"])?;
        if !(1..=11).contains(&count) {
            return Err(InvalidRequest);
        }
        return Ok(json!({"status":"funded","terms":spec,"count":count,"payment":payment}));
    }
    if spec["op"] == "timed_touch" {
        return timed::resolve(spec, input, level, payment);
    }
    if spec["op"] == "grant_temporary_hp" {
        return temporary::resolve(spec, input, level, payment);
    }
    if spec["op"] == "end_conditions" {
        return cleanse::resolve(spec, input, level, payment);
    }
    if spec["op"] == "restore_hp" {
        return restoration::resolve(spec, input, level, payment);
    }
    if spec["op"] == "save_condition" {
        return condition::quote_condition(spec, level, payment);
    }
    let (count, sides) = damage::pool(&spec["damage"], &level)?;
    let mut result = json!({"status":"quoted","shape":spec["shape"],"extent":spec["extent"],"maximum_cubes":spec["maximum_cubes"],"range_feet":spec["range_feet"],"width":spec["width"],"radius":spec["radius"],"consequences":spec["damage"]["consequences"],"direct":spec["damage"]["direct"],"area_effect":spec["damage"]["area_effect"],"level":level,"payment":payment,"count":count,"sides":sides,"program":spec["program"]});
    for key in [
        "on_death",
        "type_save",
        "mixed",
        "terrain",
        "on_failure",
        "delayed",
        "perception",
        "pools",
        "object_damage",
        "alternative",
        "visible",
    ] {
        if let Some(v) = spec["damage"].get(key) {
            result[key] = v.clone();
        }
    }
    if let Some(pools) = damage::quoted_pools(&spec["damage"], &level)? {
        result["roll_pools"] = json!(pools);
    }
    if let Some(v) = spec["damage"].get("selection") {
        let selection: damage::Selection =
            serde_json::from_value(v.clone()).map_err(|_| InvalidArtifact)?;
        result["target_limit"] =
            json!(selection.limit(&serde_json::from_value(level).map_err(|_| InvalidRequest)?)?);
        result["selection"] = v.clone();
    }
    Ok(result)
}

#[cfg(test)]
mod quote_tests {
    use super::*;
    #[test]
    fn higher_slot_charges_once_without_changing_fixed_pool() {
        let mut spec = json!({"shape":"adjacent_cubes","maximum_cubes":4,"range_feet":90,"extent":5,
            "price":1,"turn_limit":1,"level":3,"damage":{"ability":"dexterity","damage_type":"test",
            "scope":"simultaneous","success":{"kind":"floor","divisor":2},"base":4,"sides":6,
            "growth":{"basis":"fixed","base":3}}});
        let input = json!({"turn_spends":0,"dc":14,"caps":{"5":2},"remaining":{"5":2},"slot":5});
        let q = save_quote(&spec, &input).unwrap();
        assert_eq!(q["payment"], json!({"slot":5,"spent":1,"remaining":1}));
        assert_eq!(q["count"], 4);
        for field in ["extent", "maximum_cubes", "range_feet"] {
            assert_eq!(q[field], spec[field]);
        }
        for level in [
            json!({"slot":2}),
            json!({"slot":10}),
            json!({"character":5}),
        ] {
            assert!(damage::pool(&spec["damage"], &level).is_err());
        }
        spec["damage"]["growth"]["increment"] = json!(1);
        assert!(save_quote(&spec, &input).is_err());
    }

    #[test]
    fn quote_preserves_both_dimensions_without_inferring_consequences() {
        let spec = json!({"shape":"line","extent":75,"width":10,"price":1,"turn_limit":1,"level":2,"damage":{"ability":"dexterity","damage_type":"test","scope":"simultaneous","success":{"kind":"floor","divisor":2},"base":2,"sides":8,"growth":{"basis":"slot","base":2,"increment":1}}});
        let input = json!({"turn_spends":0,"dc":14,"caps":{"2":2},"remaining":{"2":2},"slot":2});
        let q = save_quote(&spec, &input).unwrap();
        for field in ["shape", "extent", "width"] {
            assert_eq!(q[field], spec[field]);
        }
        assert!(q["radius"].is_null() && q["area_effect"].is_null());
    }

    #[test]
    fn quote_only_funded_levels_and_recompute_pool() {
        let spec = json!({"price":1,"turn_limit":1,"level":2,"damage":{"ability":"constitution","damage_type":"test","scope":"one","success":{"kind":"none"},"base":2,"sides":8,"growth":{"basis":"slot","base":2,"increment":2}}});
        let mut input = json!({"turn_spends":0,"dc":14,"caps":{"1":1,"2":2,"3":2,"4":1},"remaining":{"1":1,"2":0,"3":2}});
        assert_eq!(
            save_quote(&spec, &input).unwrap()["decision"]["options"],
            json!([3])
        );
        input["slot"] = json!(2);
        assert!(save_quote(&spec, &input).is_err());
        input["slot"] = json!(3);
        let q = save_quote(&spec, &input).unwrap();
        assert_eq!(q["count"], 4);
        assert_eq!(q["payment"]["remaining"], 1);
        input["turn_spends"] = json!(1);
        assert_eq!(save_quote(&spec, &input).unwrap()["status"], "hold");
    }
}

pub mod reaction;
