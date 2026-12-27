//! An immutable result is reusable. Rolling or paying it twice is not.
use super::*;

pub(super) fn ports(p: &Value) -> Result<Value> {
    let step = &p["steps"][0];
    // Keep old signed choice artifacts readable using the same consumers.
    if step["op"] != "linked_save" {
        return Ok(
            json!({"entry":{"ability":step["ability"],"subject":{"kind":"selected","visible":step["visible_required"]}},
            "grant":{"conditions":step["conditions"],"clock":p["duration"]},"retry":step["retry"]}),
        );
    }
    let terms = &step["ports"];
    let keys = terms.as_object().ok_or(InvalidArtifact)?;
    if keys.keys().any(|k| {
        !matches!(
            k.as_str(),
            "entry" | "pool" | "grant" | "retry" | "on_repeat_failure" | "audience"
        )
    }) || !terms["entry"].is_object()
        || !(terms["pool"].is_object() || terms["grant"].is_object())
        || (keys.contains_key("retry")
            && (!terms["grant"].is_object() || terms["retry"]["event"] != "turn_end"))
        || (keys.contains_key("on_repeat_failure")
            && (terms["on_repeat_failure"] != "pool"
                || !terms["retry"].is_object()
                || !terms["pool"].is_object()))
        || list(&p["steps"])?.len() != 1
    {
        return Err(InvalidArtifact);
    }
    Ok(terms.clone())
}

pub(super) fn recipients(p: &Value, q: &Value, entry: &Value) -> Result<()> {
    let s = &entry["subject"];
    let rows = list(&q["selected"])?;
    check(!rows.is_empty())?;
    match key(&s["kind"])? {
        "selected" | "single" => {
            check(rows.len() <= capacity(p, q)? as usize)?;
            for row in rows {
                check(
                    num(&row["distance"])? <= num(&p["feet"])?
                        && (s["visible"] == false || row["visible"] == true),
                )?;
            }
        }
        "sphere" | "cone" | "center" => {
            // Host attests the complete set, including geometric exclusions.
            let area = &q["area"];
            let members = list(&area["members"])?;
            if s["kind"] == "center" {
                check(
                    area["center"] == q["target"]
                        && rows
                            .iter()
                            .any(|row| row["actor"] == q["target"] && row["distance"] == 0),
                )?;
            } else {
                check(num(&area["origin_distance"])? <= num(&p["feet"])?)?;
            }
            check(area["kind"] == s["kind"] && members.len() == rows.len())?;
            let mut ids = Set::new();
            for row in rows {
                let id = key(&row["actor"])?;
                check(
                    ids.insert(id)
                        && members.contains(&row["actor"])
                        && num(&row["distance"])? <= num(&s["radius"])?,
                )?;
            }
        }
        _ => return Err(InvalidArtifact),
    }
    Ok(())
}

pub(super) fn roll(p: &Value, q: &Value, d: &Value, faces: &Value) -> Result<u32> {
    let levels = num(&q["slot"])?
        .checked_sub(num(&p["level"])?)
        .ok_or(InvalidRequest)?;
    let extra = num(&d["growth"])?
        .checked_mul(levels)
        .ok_or(InvalidRequest)?;
    pool(
        faces,
        num(&d["count"])?.checked_add(extra).ok_or(InvalidRequest)?,
        num(&d["sides"])?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeat_requires_its_own_source() {
        let mut p = json!({"steps":[{"op":"linked_save","ports":{
            "entry":{},"pool":{},"on_repeat_failure":"pool"}}]});
        assert!(ports(&p).is_err());
        p["steps"][0]["ports"]["retry"] = json!({"event":"turn_end"});
        assert!(ports(&p).is_err());
        p["steps"][0]["ports"]["grant"] = json!({});
        assert!(ports(&p).is_ok());
    }
    #[test]
    fn area_requires_exact_distinct_members() {
        let s = json!({"subject":{"kind":"sphere","radius":8}});
        let p = json!({"feet":80});
        let mut q = json!({"area":{"kind":"sphere","origin_distance":80,"members":["b","c"]},
            "selected":[{"actor":"c","distance":8},{"actor":"b","distance":2}]});
        assert!(recipients(&p, &q, &s).is_ok());
        q["area"]["members"] = json!(["c", "c"]);
        assert!(recipients(&p, &q, &s).is_err());
    }
}
