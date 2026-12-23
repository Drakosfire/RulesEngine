//! Recompute recovery from pinned terms, current HP and supplied faces.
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
        || (spec["target"] != "single" && spec["target"] != "chosen")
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
    let group = spec["target"] == "chosen";
    let limit = if group {
        quantity(&spec["maximum_targets"])?
    } else {
        1
    };
    if limit == 0 || limit > 6 {
        return Err(InvalidArtifact);
    }
    let target = &input["recipient"];
    if target.is_null() && input["recipients"].is_null() {
        if !input["faces"].is_null() || !input["answers"].is_null() {
            return Err(InvalidRequest);
        }
        return Ok(
            json!({"status":"quoted","program":program,"range":spec["range"],"components":spec["components"],"casting_time":spec["casting_time"],"visible":spec["visible"],"count":count,"sides":sides,"modifier":modifier,"limit":limit,"radius":spec["radius_feet"]}),
        );
    }
    let mut context = input.clone();
    let obj = context.as_object_mut().ok_or(InvalidRequest)?;
    let (targets, answers, shared) = if group {
        if !target.is_null() || !input["faces"].is_null() || !input["request"].is_null() {
            return Err(InvalidRequest);
        }
        let rows = input["recipients"].as_array().ok_or(InvalidRequest)?;
        let shared = match (rows.len(), input["roll_mode"].as_str()) {
            (1, None) if input["roll_mode"].is_null() => false,
            (2.., Some("shared")) => true,
            (2.., Some("individual")) => false,
            _ => return Err(InvalidRequest),
        };
        obj.remove("answers");
        (
            rows.as_slice(),
            input["answers"].as_array().ok_or(InvalidRequest)?.clone(),
            shared,
        )
    } else {
        if target.is_null()
            || !input["recipients"].is_null()
            || !input["answers"].is_null()
            || !input["roll_mode"].is_null()
        {
            return Err(InvalidRequest);
        }
        obj.remove("faces");
        obj.remove("request");
        (
            std::slice::from_ref(target),
            if input["faces"].is_null() {
                vec![]
            } else {
                vec![json!({"request":input["request"],"faces":input["faces"]})]
            },
            false,
        )
    };
    if input["confirmed"] != true
        || targets.len() > limit as usize
        || answers.len() > if shared { 1 } else { targets.len() }
    {
        return Err(InvalidRequest);
    }
    let mut seen = std::collections::HashSet::new();
    for row in targets {
        let hp = quantity(&row["hp"])?;
        quantity(&row["temporary"])?;
        if hp == 0
            || hp >= quantity(&row["maximum"])?
            || row["defeated"] != false
            || !seen.insert(text(&row["id"])?)
        {
            return Err(InvalidRequest);
        }
    }
    let mut events = vec![];
    let mut amount = 0;
    for (i, row) in targets.iter().enumerate() {
        if i == 0 || !shared {
            let request = digest(&json!([program, context]));
            let Some(answer) = answers.get(i) else {
                return Ok(
                    json!({"status":"ask","request":request,"decision":{"kind":"healing","target":row["id"],"shared":shared,"count":count,"sides":sides,"modifier":modifier}}),
                );
            };
            let faces = answer["faces"].as_array().ok_or(InvalidRequest)?;
            if answer["request"] != request || faces.len() != count as usize {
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
            amount = u32::try_from(total).map_err(|_| InvalidRequest)?;
            context = json!([request, faces]);
        }
        let hp = quantity(&row["hp"])?;
        let restored = restored_hp(hp, quantity(&row["maximum"])?, amount);
        events.push(json!({"target":row["id"],"hp":hp+restored,"temporary":row["temporary"],"restored":restored,"lost":amount-restored}));
    }
    let mut result = if group {
        json!({"events":events})
    } else {
        events.remove(0)
    };
    result["status"] = json!("proposal");
    result["program"] = program.clone();
    result["payment"] = payment;
    result["receipt"] = json!(digest(&json!([program, input])));
    Ok(result)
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

    #[test]
    fn chosen_replay() {
        let (mut s, mut i) = setup();
        s["target"] = json!("chosen");
        s["maximum_targets"] = json!(6);
        let mut r = i.as_object_mut().unwrap().remove("recipient").unwrap();
        let mut rows = vec![];
        for n in 0..6 {
            r["id"] = json!(n.to_string());
            r["hp"] = json!(8 + n);
            rows.push(r.clone());
        }
        i["recipients"] = json!(rows);
        i["answers"] = json!([]);
        assert!(quote(&s, &i).is_err());
        i["roll_mode"] = json!("shared");
        let ask = quote(&s, &i).unwrap();
        i["answers"] = json!([{"request":ask["request"],"faces":[1,1,1,1]}]);
        let result = quote(&s, &i).unwrap();
        assert_eq!(result["events"][5]["restored"], 2);
        assert_eq!(result["events"][0]["restored"], 7);
        assert_eq!(result["payment"]["spent"], 1);
        i["roll_mode"] = json!("individual");
        assert!(quote(&s, &i).is_err());
        i["answers"] = json!([]);
        for n in 0..6 {
            let q = quote(&s, &i).unwrap();
            assert_eq!(q["decision"]["target"], n.to_string());
            i["answers"]
                .as_array_mut()
                .unwrap()
                .push(json!({"request":q["request"],"faces":[1,1,1,n+1]}));
        }
        assert_eq!(quote(&s, &i).unwrap()["events"][5]["lost"], 10);
        i["recipients"][5]["hp"] = json!(12);
        assert!(quote(&s, &i).is_err());
        i["answers"] = json!([]);
        i["recipients"][5]["id"] = json!("0");
        assert!(quote(&s, &i).is_err());
        i["recipients"] = json!(rows);
        r["id"] = json!("7");
        i["recipients"].as_array_mut().unwrap().push(r);
        assert!(quote(&s, &i).is_err());
    }
}
