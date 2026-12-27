use super::*;
impl Area<'_> {
    pub(super) fn immune(&self, id: &str, condition: &str) -> bool {
        self.actors[id]["immunities"]
            .as_array()
            .is_some_and(|v| v.iter().any(|x| x == condition))
    }
    pub(super) fn damage(&mut self, id: &str, pool: &Value, amount: u32) -> Result<Value> {
        let result = impact(
            self.life,
            self.policy,
            &mut self.actors[id],
            id,
            pool,
            amount,
            false,
        )?;
        if result["life"]["dead"] == true || result["life"]["incapacitated"] == true {
            self.actors[id]["focus"] = Value::Null;
        }
        Ok(result)
    }
    fn due(&mut self, id: &str, event: Option<&str>, row: &Value) -> Result<bool> {
        let s = &self.terms["save"];
        if s.is_null() || self.object(id) || (s["exclude_caster"] == true && self.q["caster"] == id)
        {
            return Ok(false);
        }
        let Some(event) = event else {
            return Ok(false);
        };
        let mut matched = false;
        for item in list(&s["when"])? {
            matched |= match key(item)? {
                "standing" => event == "initial" && flag(&row["standing"])?,
                "entry" => matches!(event, "first_entry" | "entry"),
                v => v == event,
            };
        }
        Ok(matched && (s["once"] != true || self.clock.charge(id, "save")))
    }
    pub(super) fn save(&self, id: &str, s: &Value, roll: &Value, out: &mut Value) -> Result<bool> {
        let grant = &s["grant"];
        let disadvantaged =
            self.active(id) && grant["speed_zero"] == true && s["ability"] == "Dexterity";
        let result = contributions::contest(roll, false, disadvantaged, 0)?;
        let dc = num(&self.q["grant"]["dc"])?;
        check(dc > 0)?;
        let pass = saved(
            &roll["ability"],
            &s["ability"],
            result["total"].as_i64().ok_or(InvalidRequest)?,
            dc,
        )?;
        out["passed"] = json!(pass);
        out["roll"] = result;
        Ok(pass)
    }
    pub(super) fn expose(&mut self, id: &str, event: Option<&str>, row: &Value) -> Result<Value> {
        let mut out = if self.terms.get("subscriptions").is_some() {
            self.dispatch(id, event, row)?
        } else {
            check(row.get("answers").is_none())?;
            json!({})
        };
        if !self.due(id, event, row)? {
            check(row.get("save").is_none() && row.get("damage").is_none())?;
            return Ok(out);
        }
        let s = &self.terms["save"];
        let grant = &s["grant"];
        let pass = self.save(id, s, &row["save"], &mut out)?;
        let damage = &s["pool"];
        if damage.is_object() && (!pass || damage.get("divisor").is_some()) {
            let raw = outcomes::roll(self.p, self.q, damage, &row["damage"])?;
            let amount = if pass {
                raw.checked_div(num(&damage["divisor"])?)
                    .ok_or(InvalidArtifact)?
            } else {
                raw
            };
            out["damage"] = self.damage(id, damage, amount)?;
        } else {
            check(row.get("damage").is_none())?;
        }
        if s["truth"] == true {
            out["known_to"] = self.q["caster"].clone();
            if !pass {
                self.grant.insert(id.into());
                out["aware"] = json!(true);
            }
        }
        if !pass {
            if s["break_focus"] == true {
                self.actors[id]["focus"] = Value::Null;
                out["focus_lost"] = json!(true);
            }
            if grant.is_object() {
                let label = key(&grant["label"])?;
                if self.immune(id, label) {
                    out["immune"] = json!(true);
                } else if grant["until"] == "stand" {
                    self.actors[id]["actor"]["prone"] = json!(true);
                } else {
                    self.grant.insert(id.into());
                }
            }
        }
        Ok(out)
    }
}
