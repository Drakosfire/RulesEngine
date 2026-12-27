//! An immutable result is reusable. Rolling or paying it twice is not.
use super::*;

pub(super) fn recipients(p: &Value, q: &Value, entry: &Value) -> Result<()> {
    let s = &entry["subject"];
    let rows = list(&q["selected"])?;
    check(!rows.is_empty())?;
    match key(&s["kind"])? {
        "event_source" => {
            check(p["window"].is_object() && rows.len() == 1 && rows[0]["actor"] == q["target"])?;
        }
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
    pool(faces, actions::quantity(d, p, q)?, num(&d["sides"])?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeat_requires_its_own_source() {
        let mut p = json!({"save":{"entry":{},"pool":{},"on_repeat_failure":"pool"}});
        assert!(actions::validate(&p).is_err());
        p["save"]["retry"] = json!({"event":"turn_end"});
        assert!(actions::validate(&p).is_err());
        p["save"]["grant"] = json!({});
        assert!(actions::validate(&p).is_ok());
    }
    #[test]
    fn rejects_ambiguous_entry_and_dropped_obligations() {
        for v in [
            json!({"attack":{},"save":{}}),
            json!({"save":{"entry":{},"grant":{}},"repeat":{}}),
            json!({"attack":{},"automatic":{}}),
            json!({"save":{"entry":{},"grant":{},"unknown":{}}}),
        ] {
            assert!(actions::validate(&v).is_err());
        }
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
