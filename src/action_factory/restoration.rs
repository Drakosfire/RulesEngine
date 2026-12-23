//! Recompute a single recipient from pinned terms, current HP and supplied faces.
use super::*;
use crate::lifecycle::subscriptions::life::restored_hp;

fn quantity(x: &Value) -> Result<u32, EvaluationError> {
    number(x)?.try_into().map_err(|_| InvalidRequest)
}

pub(super) fn resolve(
    spec: &Value,
    input: &Value,
    level: Value,
    payment: Value,
) -> Result<Value, EvaluationError> {
    if spec["policy"] != json!({"cap":"maximum_hp","excess":"lost"})
        || spec["restore_temporary"] != false
        || spec["target"] != "single"
        || payment.is_null()
    {
        return Err(InvalidArtifact);
    }
    let score = quantity(&input["score"])?;
    let modifier = spec["modifiers"]
        .get(score.checked_sub(1).ok_or(InvalidRequest)? as usize)
        .and_then(Value::as_i64)
        .ok_or(InvalidRequest)?;
    let growth: damage::Growth =
        serde_json::from_value(spec["growth"].clone()).map_err(|_| InvalidArtifact)?;
    let count = growth.quantity(
        quantity(&spec["base"])?,
        &serde_json::from_value(level).map_err(|_| InvalidRequest)?,
    )?;
    let sides = quantity(&spec["sides"])?;
    let program = &spec["program"];
    let target = &input["recipient"];
    if target.is_null() {
        if !input["faces"].is_null() {
            return Err(InvalidRequest);
        }
        return Ok(
            json!({"status":"quoted","program":program,"range":spec["range"],"components":spec["components"],"casting_time":spec["casting_time"],"visible":spec["visible"],"count":count,"sides":sides,"modifier":modifier}),
        );
    }
    let id = text(&target["id"])?;
    let hp = quantity(&target["hp"])?;
    let max = quantity(&target["maximum"])?;
    let temporary = quantity(&target["temporary"])?;
    if hp == 0 || hp >= max || target["defeated"] != false || input["confirmed"] != true {
        return Err(InvalidRequest);
    }
    let mut context = input.clone();
    let obj = context.as_object_mut().ok_or(InvalidRequest)?;
    obj.remove("faces");
    obj.remove("request");
    let request = digest(&json!([program, context]));
    if input["faces"].is_null() {
        return Ok(
            json!({"status":"ask","request":request,"decision":{"kind":"healing","target":id,"count":count,"sides":sides,"modifier":modifier}}),
        );
    }
    let faces = input["faces"].as_array().ok_or(InvalidRequest)?;
    if input["request"] != request || faces.len() != count as usize {
        return Err(InvalidRequest);
    }
    let mut total = modifier;
    for face in faces {
        let face = quantity(face)?;
        if !(1..=sides).contains(&face) {
            return Err(InvalidRequest);
        }
        total += i64::from(face);
    }
    let amount = u32::try_from(total).map_err(|_| InvalidRequest)?;
    let restored = restored_hp(hp, max, amount);
    Ok(
        json!({"status":"proposal","program":program,"target":id,"payment":payment,"hp":hp+restored,"temporary":temporary,"restored":restored,"lost":amount-restored,"receipt":digest(&json!([program,input]))}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (Value, Value) {
        (
            json!({"op":"restore_hp","price":1,"turn_limit":1,"level":1,"base":2,"sides":8,"growth":{"basis":"slot","base":1,"increment":2},"modifiers":[-1,3],"program":"synthetic","target":"single","policy":{"cap":"maximum_hp","excess":"lost"},"restore_temporary":false}),
            json!({"score":2,"slot":2,"turn_spends":0,"caps":{"2":2},"remaining":{"2":1},"confirmed":true,"recipient":{"id":"ally","hp":8,"maximum":15,"temporary":4,"defeated":false}}),
        )
    }
    #[test]
    fn one_modifier_and_real_hp_only() {
        let (s, mut i) = setup();
        let ask = quote(&s, &i).unwrap();
        assert_eq!(ask["decision"]["count"], 4);
        i["request"] = ask["request"].clone();
        i["faces"] = json!([1, 2, 3, 4]);
        let result = quote(&s, &i).unwrap();
        assert_eq!(result["restored"], 7);
        assert_eq!(result["lost"], 6);
        assert_eq!(result["temporary"], 4);
        assert_eq!(result["payment"]["remaining"], 0);
        for bad in [
            json!([0, 2, 3, 4]),
            json!([9, 2, 3, 4]),
            json!([2]),
            json!([true, 2, 3, 4]),
        ] {
            i["faces"] = bad;
            assert!(quote(&s, &i).is_err());
        }
        i["faces"] = json!([1, 2, 3, 4]);
        i["recipient"]["hp"] = json!(7);
        assert!(quote(&s, &i).is_err());
    }
    #[test]
    fn reject_uncertain_recipient_and_unfunded_cast() {
        let (s, i) = setup();
        for (k, v) in [
            ("hp", json!(0)),
            ("maximum", Value::Null),
            ("maximum", json!(8)),
            ("defeated", json!(true)),
        ] {
            let mut x = i.clone();
            x["recipient"][k] = v;
            assert!(quote(&s, &x).is_err());
        }
        let mut x = i.clone();
        x["turn_spends"] = json!(1);
        assert_eq!(quote(&s, &x).unwrap()["status"], "hold");
        let mut x = i.clone();
        x["remaining"]["2"] = json!(0);
        assert_eq!(quote(&s, &x).unwrap()["status"], "hold");
        let mut x = i.clone();
        x["score"] = json!(0);
        assert!(quote(&s, &x).is_err());
    }
}
