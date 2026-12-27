//! Answer keys identify the compiled step. Only observed occurrences choose the step.
//! A simultaneous pool is rolled once before visiting any occupants.
use super::*;

fn watches(step: &Value, event: &str) -> Result<bool> {
    Ok(list(&step["when"])?
        .iter()
        .any(|k| k == event || (k == "entry" && event == "first_entry")))
}

fn valid_side(origin: &Value, side: &str) -> Result<()> {
    check(matches!(side, "left" | "right" | "inside" | "outside"))?;
    check(matches!(
        (key(&origin["layout"])?, side),
        ("line", "left" | "right") | ("ring", "inside" | "outside")
    ))
}
fn nearby(origin: &Value, e: &Value, reach: u32) -> Result<bool> {
    let side = key(&e["side"])?;
    valid_side(origin, side)?;
    Ok(num(&e["distance"])? <= reach && side == origin["side"])
}

impl Area<'_> {
    pub(super) fn prepare(&mut self, selected: &[Value]) -> Result<()> {
        let Some(steps) = self.terms.get("subscriptions") else {
            return Ok(());
        };
        let steps = steps.as_object().ok_or(InvalidArtifact)?;
        check(!steps.is_empty() && self.terms.get("save").is_none())?;
        let occupied = selected
            .iter()
            .any(|v| v["actor"].as_str().is_some_and(|id| !self.object(id)));
        let mut side = false;
        for (id, s) in steps {
            side |= s.get("reach").is_some();
            if occupied && watches(s, "initial")? && s["shared"] == true {
                let raw = outcomes::roll(self.p, self.q, &s["pool"], &self.q["shared"][id])?;
                self.shared.insert(id.clone(), raw);
            }
        }
        if let Some(provided) = self.q.get("shared") {
            check(
                provided
                    .as_object()
                    .is_some_and(|m| m.len() == self.shared.len()),
            )?;
        }
        let o = &self.q["origin"];
        if side {
            valid_side(o, key(&o["side"])?)?;
        } else {
            check(o.get("side").is_none())?;
        }
        Ok(())
    }

    pub(super) fn dispatch(
        &mut self,
        who: &str,
        event: Option<&str>,
        row: &Value,
    ) -> Result<Value> {
        let mut receipts = json!({});
        let answers = row.get("answers");
        check(row.get("save").is_none() && row.get("damage").is_none())?;
        let mut count = 0;
        let steps = &self.terms["subscriptions"];
        for (id, s) in steps.as_object().ok_or(InvalidArtifact)? {
            if !self.clock.active || self.object(who) {
                continue;
            }
            let matched = if let Some(kind) = event {
                watches(s, kind)?
            } else if row["kind"] == "turn_end" && !self.inside(who) && s.get("reach").is_some() {
                nearby(&self.q["origin"], row, num(&s["reach"])?)?
            } else {
                false
            };
            if !matched || (s["once"] == true && !self.clock.charge(who, id)) {
                continue;
            }
            count += 1;
            let answer = &row["answers"][id];
            actions::fields(answer, &["save", "damage"])?;
            let mut receipt = json!({});
            let passed = if s.get("ability").is_some() {
                actions::fields(
                    &answer["save"],
                    &["ability", "modifier", "faces", "advantage", "disadvantage"],
                )?;
                self.save(who, s, &answer["save"], &mut receipt)?
            } else {
                check(answer.get("save").is_none())?;
                false
            };
            let pool = &s["pool"];
            let raw = if event == Some("initial") && s["shared"] == true {
                check(answer.get("damage").is_none())?;
                *self.shared.get(id).ok_or(InvalidRequest)?
            } else {
                outcomes::roll(self.p, self.q, pool, &answer["damage"])?
            };
            let amount = if passed {
                raw.checked_div(num(&s["divisor"])?)
                    .ok_or(InvalidArtifact)?
            } else {
                raw
            };
            receipt["raw"] = json!(raw);
            receipt["kind"] = pool["kind"].clone();
            receipt["damage"] = self.damage(who, pool, amount)?;
            receipts[id] = receipt;
        }
        check(match answers {
            None => count == 0,
            Some(v) => v.as_object().is_some_and(|a| a.len() == count),
        })?;
        Ok(json!({"steps":receipts}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trigger_is_not_a_charge() {
        let s = json!({"when":["first_entry","end"]});
        assert!(watches(&s, "first_entry").unwrap() && watches(&s, "end").unwrap());
        assert!(!watches(&s, "entry").unwrap() && !watches(&s, "initial").unwrap());
    }
    #[test]
    fn edge_observation_is_relative_to_the_bound_side() {
        let o = json!({"layout":"line","side":"right"});
        for (side, feet, hit) in [("right", 5, true), ("right", 6, false), ("left", 1, false)] {
            assert_eq!(
                nearby(&o, &json!({"side":side,"distance":feet}), 5).unwrap(),
                hit
            );
        }
        assert!(nearby(&o, &json!({"side":"inside","distance":0}), 5).is_err());
        assert!(nearby(&o, &json!({"side":"left"}), 5).is_err());
    }
}
