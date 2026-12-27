use super::*;
use applicability::interactions::roll_mode;

impl Area<'_> {
    fn attempt(&mut self, id: &str, e: &Value, skills: &[&str]) -> Result<bool> {
        let roll = &e["check"];
        check(
            self.clock.own(id)
                && self.clock.once(id)
                && flag(&e["action_available"])?
                && skills.contains(&key(&roll["skill"])?),
        )?;
        let value = contributions::contest(roll, false, false, 0)?;
        Ok(value["total"].as_i64().ok_or(InvalidRequest)?
            >= i64::from(num(&self.q["grant"]["dc"])?))
    }
    fn walk(&mut self, id: &str, e: &Value) -> Result<Value> {
        let mut out = json!({});
        let feet = num(&e["feet"])?;
        let grant = &self.terms["save"]["grant"];
        let forced = flag(&e["forced"])?;
        let terrain = self.terms["passive"].get("terrain");
        let extra = if let Some(v) = terrain { num(v)? } else { 0 };
        let mut rate = 1 + u64::from(extra.max(num(&e["other_terrain"])?));
        if let Some(cost) = self.terms["passive"].get("cost") {
            rate = rate.max(u64::from(num(cost)?));
        }
        if !forced {
            check(!(self.active(id) && grant["speed_zero"] == true))?;
            if self.actors[id]["actor"]["prone"] == true {
                check(flag(&e["crawl"])?)?;
                rate += u64::from(num(&grant["crawl"])?);
            }
        }
        out["cost"] = json!(if forced {
            0
        } else {
            rate.checked_mul(u64::from(feet)).ok_or(InvalidRequest)?
        });
        if let Some(t) = self.terms.get("travel") {
            let balance = self.travel.entry(id.to_owned()).or_default();
            let total = balance.checked_add(feet).ok_or(InvalidRequest)?;
            let size = num(&t["feet"])?;
            check(size > 0)?;
            let steps = total / size;
            *balance = total % size;
            let rolls = list(&e["rolls"])?;
            check(rolls.len() == steps as usize)?;
            let mut hits = vec![];
            for roll in rolls {
                let raw = pool(roll, num(&t["count"])?, num(&t["sides"])?)?;
                hits.push(self.damage(id, t, raw)?);
            }
            out["hits"] = json!(hits);
        } else {
            check(e.get("rolls").is_none())?;
        }
        Ok(out)
    }

    fn attack(&self, id: &str, e: &Value) -> Result<Value> {
        let target = key(&e["against"])?;
        self.actor(target)?;
        let passive = &self.terms["passive"];
        let grant = &self.terms["save"]["grant"];
        let mut advantage = flag(&e["advantage"])?;
        let mut disadvantage = flag(&e["disadvantage"])?;
        if grant["speed_zero"] == true && self.active(target) {
            advantage = true;
        }
        if self.active(id) && grant.is_object() {
            disadvantage = true;
        }
        if self.actors[id]["actor"]["prone"] == true {
            disadvantage = true;
        }
        if self.actors[target]["actor"]["prone"] == true {
            let close = num(&e["feet"])? <= num(&grant["near"])?;
            advantage |= close;
            disadvantage |= !close;
        }
        if self.clock.active && passive["obscured"] == true {
            advantage |= flag(&e["attacker_obscured"])?;
            disadvantage |= flag(&e["target_obscured"])?;
        }
        Ok(json!({"mode":roll_mode(advantage,disadvantage,"normal")}))
    }

    pub(super) fn observe(&mut self, id: &str, kind: &str, e: &Value) -> Result<Value> {
        let grant = &self.terms["save"]["grant"];
        let passive = &self.terms["passive"];
        let live = self.clock.active;
        let state = self.status(id);
        match kind {
            "escape" => {
                check(self.active(id))?;
                let skill = key(&grant["escape"])?;
                let escaped = self.attempt(id, e, &[skill])?;
                if escaped {
                    self.grant.remove(id);
                }
                Ok(json!({"escaped":escaped,"spent":"Action"}))
            }
            "stand" => {
                let speed = num(&e["speed"])?;
                let cost = speed
                    .checked_div(num(&grant["stand"])?)
                    .ok_or(InvalidArtifact)?;
                check(
                    self.clock.own(id)
                        && speed > 0
                        && num(&e["remaining"])? >= cost
                        && state["prone"] == true,
                )?;
                self.actors[id]["actor"]["prone"] = json!(false);
                Ok(json!({"cost":cost}))
            }
            "search" => {
                check(live && self.terms.get("travel").is_some() && !self.inside(id))?;
                let known = flag(&self.actors[id]["saw_creation"])? || self.seen.contains(id);
                check(!known)?;
                let discovered =
                    self.attempt(id, e, &["Wisdom (Perception)", "Wisdom (Survival)"])?;
                if discovered {
                    self.seen.insert(id.into());
                }
                Ok(json!({"recognized":discovered,"spent":"Action"}))
            }
            "move" if live => self.walk(id, e),
            "attack" => self.attack(id, e),
            "defense" => {
                let old = num(&e["other_cover"])?;
                let mut ac = old;
                let mut dex = old;
                if live && passive["cover"].is_object() && flag(&e["behind"])? {
                    ac = ac.max(num(&passive["cover"]["ac_bonus"])?);
                    dex = dex.max(num(&passive["cover"]["dex_save_bonus"])?);
                }
                Ok(
                    json!({"ac_bonus":ac,"dex_save_bonus":dex,"dex_disadvantage":state["speed_zero"]}),
                )
            }
            "damage" => {
                let amount = num(&e["incoming"])?;
                let damage_type = key(&e["damage_type"])?;
                if state["thunder_immunity"] == true && passive["immune"] == damage_type {
                    return Ok(json!({"taken":0,"immune":true}));
                }
                self.damage(id, &json!({"kind":damage_type}), amount)
            }
            "action" => {
                let action = key(&e["cost"])?;
                check(matches!(action, "Action" | "Bonus Action" | "Reaction"))?;
                let blocked = self.active(id)
                    && grant["block"]
                        .as_array()
                        .is_some_and(|x| x.iter().any(|a| a == action));
                let verbal = flag(&e["verbal"])?;
                Ok(json!({"blocked":blocked || (verbal && state["verbal_blocked"]==true)}))
            }
            "sight" => {
                let crosses = flag(&e["crosses"])?;
                Ok(json!({"blocked":live && passive["blocks_sight"]==true && crosses}))
            }
            "speech" => {
                let prohibited = state["truth_required"] == true && flag(&e["deliberate_lie"])?;
                let suppressed =
                    live && passive["silence"] == true && (self.inside(id) || flag(&e["crosses"])?);
                Ok(json!({"prohibited":prohibited,"suppressed":suppressed}))
            }
            "check" => {
                let sight = live
                    && passive["obscured"] == true
                    && e["requires"] == "sight"
                    && flag(&e["obscured"])?;
                let hearing = state["deafened"] == true && e["requires"] == "hearing";
                let poisoned = self.active(id) && grant["label"] == "Poisoned";
                if let Some(rule) = passive.get("check_modifier") {
                    return observed_check(rule, e, live, poisoned, sight || hearing);
                }
                Ok(json!({"automatic_failure":sight||hearing,"disadvantage":poisoned}))
            }
            "enter" if live && self.terms.get("travel").is_some() => Ok(
                json!({"recognized":flag(&self.actors[id]["saw_creation"])?||self.seen.contains(id)}),
            ),
            "wind" | "turn_start" | "turn_end" | "elapse" | "concentration_end" | "end_area"
            | "enter" | "exit" | "coverage" | "move" => Ok(Value::Null),
            _ => Err(InvalidRequest),
        }
    }
}

// Membership of the observer says nothing about the perceived space.
// The host supplies that spatial observation. The rule determines the mode.
fn observed_check(
    rule: &Value,
    e: &Value,
    live: bool,
    poisoned: bool,
    automatic: bool,
) -> Result<Value> {
    actions::fields(rule, &["check", "requires", "mode"])?;
    check(rule["mode"] == "disadvantage")?;
    let matches = key(&e["skill"])? == key(&rule["check"])?
        && key(&e["requires"])? == key(&rule["requires"])?;
    let affected = live && matches && flag(&e["subject_inside"])?;
    let disadvantage = poisoned || affected;
    let mut out = json!({"automatic_failure":automatic,"disadvantage":disadvantage});
    if let Some(roll) = e.get("roll") {
        check(!automatic)?;
        actions::fields(roll, &["advantage", "disadvantage", "faces", "modifier"])?;
        out["roll"] = contributions::contest(roll, false, disadvantage, 0)?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subject_scope_and_roll_mode_are_independent() {
        let rule = json!({"check":"Wisdom (Perception)","requires":"sight","mode":"disadvantage"});
        let mut event = json!({"skill":"Wisdom (Perception)","requires":"sight","subject_inside":true,
            "roll":{"faces":[16,4],"advantage":false,"disadvantage":false,"modifier":2}});
        let result = observed_check(&rule, &event, true, false, false).unwrap();
        assert_eq!(result["roll"]["total"], 6);
        assert_eq!(result["automatic_failure"], false);
        event["roll"]["advantage"] = json!(true);
        assert!(observed_check(&rule, &event, true, false, false).is_err());
        event["roll"]["faces"] = json!([11]);
        let cancelled = observed_check(&rule, &event, true, false, false).unwrap();
        assert_eq!(cancelled["roll"]["mode"], "normal");
        event["roll"]["advantage"] = json!(false);
        assert_eq!(
            observed_check(&rule, &event, false, false, false).unwrap()["disadvantage"],
            false
        );
        event["subject_inside"] = json!(false);
        assert_eq!(
            observed_check(&rule, &event, true, false, false).unwrap()["disadvantage"],
            false
        );
        event["subject_inside"] = Value::Null;
        assert!(observed_check(&rule, &event, true, false, false).is_err());
        for (skill, sense) in [
            ("Wisdom (Perception)", "hearing"),
            ("Intelligence (Investigation)", "sight"),
        ] {
            let check = json!({"skill":skill,"requires":sense,"subject_inside":true});
            assert_eq!(
                observed_check(&rule, &check, true, false, false).unwrap()["disadvantage"],
                false
            );
            assert_eq!(
                observed_check(&rule, &check, true, true, false).unwrap()["disadvantage"],
                true
            );
        }
    }
}
