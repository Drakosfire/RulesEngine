//! Project eligible choices and settle one recipient from the same live facts.
use super::*;
use crate::lifecycle::subscriptions::life::restored_hp;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipient {
    hp: u32,
    maximum: u32,
    temporary: u32,
    conditions: Vec<String>,
    // Server-owned projection of active, program-verified prohibitions.
    #[serde(default)]
    regain_hp_blocked: bool,
}

pub(super) fn resolve(
    spec: &Value,
    input: &Value,
    level: Value,
    payment: Value,
) -> Result<Value, EvaluationError> {
    let mode = text(&spec["removal"]["mode"])?;
    let names = spec["removal"]["names"].as_array().ok_or(InvalidArtifact)?;
    if spec["target"] != "single"
        || !matches!(mode, "one" | "all")
        || names.is_empty()
        || payment.is_null()
    {
        return Err(InvalidArtifact);
    }
    if ["faces", "answers", "roll_mode", "recipient", "recipients"]
        .iter()
        .any(|k| input.get(k).is_some())
        || number(&input["revision"])? == 0
        || text(&input["cast"])?.is_empty()
        || text(&input["actor"])?.is_empty()
    {
        return Err(InvalidRequest);
    }
    let amount = if let Some(flat) = spec.get("flat") {
        if spec["policy"] != json!({"cap":"maximum_hp","excess":"lost"})
            || spec["restore_temporary"] != false
        {
            return Err(InvalidArtifact);
        }
        let gap = number(&level["slot"])?
            .checked_sub(number(&spec["level"])?)
            .ok_or(InvalidRequest)?;
        let extra = number(&spec["increment"])?;
        let base = number(flat)?;
        extra
            .checked_mul(gap)
            .and_then(|v| v.checked_add(base))
            .and_then(|v| u32::try_from(v).ok())
            .ok_or(InvalidArtifact)?
    } else {
        0
    };
    let mut options = serde_json::Map::new();
    for (id, data) in input["candidates"].as_object().ok_or(InvalidRequest)? {
        let row: Recipient = serde_json::from_value(data.clone()).map_err(|_| InvalidRequest)?;
        if id.trim().is_empty()
            || row.hp == 0
            || row.maximum < row.hp
            || row.maximum > 999999
            || row.temporary > 999999
        {
            return Err(InvalidRequest);
        }
        let mut available = vec![];
        let mut ambiguous = false;
        for label in names {
            let name = text(label)?;
            match row
                .conditions
                .iter()
                .filter(|c| c.eq_ignore_ascii_case(name))
                .count()
            {
                0 => (),
                1 => available.push(name),
                _ => ambiguous = true,
            }
        }
        let restored = if row.regain_hp_blocked {
            0
        } else {
            restored_hp(row.hp, row.maximum, amount)
        };
        if ambiguous || (available.is_empty() && (mode == "one" || restored == 0)) {
            continue;
        }
        options.insert(id.clone(), json!({"choices":available,"restored":restored}));
    }
    let program = &spec["program"];
    if input.get("target").is_none() {
        if input.get("choice").is_some() || input.get("confirmed").is_some() {
            return Err(InvalidRequest);
        }
        return Ok(
            json!({"status":"quoted","program":program,"removal":spec["removal"],"range":spec["range"],"casting_time":spec["casting_time"],"components":spec["components"],"visible":spec["visible"],"amount":amount,"options":options}),
        );
    }
    let target = text(&input["target"])?;
    let option = options.get(target).ok_or(InvalidRequest)?;
    if input["confirmed"] != true {
        return Err(InvalidRequest);
    }
    let removed = if mode == "one" {
        let choice = text(&input["choice"])?;
        if !option["choices"]
            .as_array()
            .ok_or(InvalidRequest)?
            .contains(&json!(choice))
        {
            return Err(InvalidRequest);
        }
        json!([choice])
    } else {
        if input.get("choice").is_some() {
            return Err(InvalidRequest);
        }
        option["choices"].clone()
    };
    let row = &input["candidates"][target];
    Ok(
        json!({"status":"proposal","target":target,"program":program,"payment":payment,
        "removed":removed,"hp":number(&row["hp"])?+number(&option["restored"])?,"restored":option["restored"],"temporary":row["temporary"]}),
    )
}
