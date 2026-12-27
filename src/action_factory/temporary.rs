//! An instantaneous grant is not healing. Only the caster's buffer may change.
use super::*;

pub(super) fn resolve(
    spec: &Value,
    input: &Value,
    level: Value,
    payment: Value,
) -> Result<Value, EvaluationError> {
    let policy = &spec["policy"];
    if spec["target"] != "caster"
        || spec["range"] != "Self"
        || spec["casting_time"] != "Action"
        || spec["concentration"] != false
        || spec["price"] != 1
        || spec["turn_limit"] != 1
        || policy["choices"] != json!(["keep_old", "take_new"])
        || policy["end_events"] != json!(["depletion", "finish_long_rest"])
        || policy["damage_order"] != json!(["temporary_hit_points", "actual_hit_points"])
        || policy["counts_as_healing"] != false
        || policy["restored_by_healing"] != false
        || text(&spec["components"])?.is_empty()
        || text(&spec["program"])?.is_empty()
    {
        return Err(InvalidArtifact);
    }
    let old = number(&input["temporary"])?;
    let hp = number(&input["hp"])?;
    if old > 999999
        || hp == 0
        || hp > number(&input["maximum"])?
        || text(&input["actor"])?.is_empty()
        || text(&input["cast"])?.is_empty()
        || number(&input["revision"])? == 0
        || ["recipient", "recipients", "targets", "roll_mode"]
            .iter()
            .any(|k| input.get(k).is_some())
    {
        return Err(InvalidRequest);
    }
    let count = number(&spec["base"])?;
    let sides = number(&spec["sides"])?;
    let tiers = number(&level["slot"])?
        .checked_sub(number(&spec["level"])?)
        .ok_or(InvalidRequest)?;
    let extra = number(&spec["extra_per_slot"])?;
    let flat = number(&spec["flat"])?;
    if count == 0 || sides < 2 || flat == 0 || extra == 0 {
        return Err(InvalidArtifact);
    }
    let bonus = tiers
        .checked_mul(extra)
        .and_then(|v| v.checked_add(flat))
        .ok_or(InvalidArtifact)?;
    let mut state = input.clone();
    let answers = state
        .as_object_mut()
        .ok_or(InvalidRequest)?
        .remove("answers")
        .ok_or(InvalidRequest)?;
    let answers = answers.as_array().ok_or(InvalidRequest)?;
    state
        .as_object_mut()
        .ok_or(InvalidRequest)?
        .remove("confirmed");
    let roll = digest(&json!([spec, state]));
    if answers.is_empty() {
        return Ok(
            json!({"status":"ask","program":spec["program"],"request":roll,"decision":{
            "kind":"temporary","count":count,"sides":sides,"modifier":bonus,"components":spec["components"],
            "casting_time":spec["casting_time"],"current":old}}),
        );
    }
    let first = &answers[0];
    let faces = first["value"]["faces"].as_array().ok_or(InvalidRequest)?;
    if first["request"] != roll
        || faces.len() as u64 != count
        || first["value"] != json!({"faces":faces})
        || input["confirmed"] != true
    {
        return Err(InvalidRequest);
    }
    let mut offer = bonus;
    for die in faces {
        let face = number(die)?;
        if !(1..=sides).contains(&face) {
            return Err(InvalidRequest);
        }
        offer = offer.checked_add(face).ok_or(InvalidRequest)?;
    }
    if offer > 999999 {
        return Err(InvalidRequest);
    }
    let choice = digest(&json!([roll, first, old, offer]));
    let selected = match (old, answers.as_slice()) {
        (0, [_]) => "take_new",
        (1.., [_]) => {
            return Ok(
                json!({"status":"ask","request":choice,"program":spec["program"],
            "decision":{"kind":"replacement","current":old,"offer":offer,"options":policy["choices"]}}),
            )
        }
        (1.., [_, reply]) if reply["request"] == choice => text(&reply["value"])?,
        _ => return Err(InvalidRequest),
    };
    let next = replacement(old, offer, selected)?;
    Ok(
        json!({"status":"proposal","cast":input["cast"],"target":input["actor"],"program":spec["program"],
        "payment":payment,"current":old,"offer":offer,"choice":selected,"temporary":next,"receipt":digest(input)}),
    )
}

pub(crate) fn replacement(old: u64, offer: u64, selected: &str) -> Result<u64, EvaluationError> {
    match selected {
        "keep_old" => Ok(old),
        "take_new" => Ok(offer),
        _ => Err(InvalidRequest),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> (Value, Value) {
        (
            json!({"op":"grant_temporary_hp","program":"opaque","level":2,"turn_limit":1,"price":1,
        "casting_time":"Action","components":"S","concentration":false,"target":"caster","range":"Self",
        "base":1,"sides":6,"flat":2,"extra_per_slot":3,
        "policy":{"choices":["keep_old","take_new"],"end_events":["depletion","finish_long_rest"],
        "damage_order":["temporary_hit_points","actual_hit_points"],"counts_as_healing":false,"restored_by_healing":false}}),
            json!({"temporary":12,"hp":20,"maximum":20,"actor":"x","cast":"c","revision":2,
          "turn_spends":0,"slot":3,"caps":{"3":2},"remaining":{"3":1},"answers":[]}),
        )
    }
    fn rolled(spec: &Value, mut data: Value) -> Value {
        let q = quote(spec, &data).unwrap();
        assert_eq!(q["decision"]["modifier"], 5);
        data["confirmed"] = json!(true);
        data["answers"] = json!([{"request":q["request"],"value":{"faces":[2]}}]);
        data
    }
    #[test]
    fn keep_or_take_even_if_smaller() {
        let (spec, data) = fixture();
        let mut trial = rolled(&spec, data);
        let q = quote(&spec, &trial).unwrap();
        assert_eq!(q["decision"]["offer"], 7);
        trial["answers"].as_array_mut().unwrap().push(Value::Null);
        for (name, want) in [("keep_old", 12), ("take_new", 7)] {
            trial["answers"][1] = json!({"request":q["request"],"value":name});
            let out = quote(&spec, &trial).unwrap();
            assert_eq!(out["temporary"], want);
            assert_eq!(out["payment"], json!({"slot":3,"spent":1,"remaining":0}));
        }
        trial["answers"][0]["value"]["faces"] = json!([4]);
        assert!(quote(&spec, &trial).is_err());
    }
    #[test]
    fn empty_pool_applies_once_and_rejects_stale_or_invalid_rolls() {
        let (spec, mut data) = fixture();
        data["temporary"] = json!(0);
        let mut trial = rolled(&spec, data);
        assert_eq!(quote(&spec, &trial).unwrap()["temporary"], 7);
        for (k, v) in [("hp", 0), ("revision", 3), ("temporary", 8)] {
            let mut changed = trial.clone();
            changed[k] = json!(v);
            assert!(quote(&spec, &changed).is_err());
        }
        trial["answers"][0]["value"]["faces"] = json!([7]);
        assert!(quote(&spec, &trial).is_err());
    }
}
