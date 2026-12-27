//! Resolve reactions to host-observed events against the current source set.
use super::*;

impl Cast<'_> {
    fn roll(&self, e: &Value, kind: &str, who: &str, target: &str) -> Result<Value> {
        let mut adv = false;
        let mut dis = false;
        let mut dice = vec![];
        if let Some(condition) = self.spec.get("condition") {
            if who == self.caster
                && self.active.contains(target)
                && kind == "check"
                && flag(&e["social"])?
            {
                adv = condition["interaction"] == "advantage";
            }
        }
        if let Some(terms) = self.spec.get("rolls") {
            for term in list(terms)? {
                if term["event"] != kind {
                    continue;
                }
                let subject = match key(&term["role"])? {
                    "actor" => who,
                    "target" => target,
                    _ => return Err(InvalidArtifact),
                };
                if !self.active.contains(subject) {
                    continue;
                }
                if let Some(options) = term.get("except_senses") {
                    let senses = list(&e["perceives_with"])?;
                    if list(options)?.iter().any(|s| senses.contains(s)) {
                        continue;
                    }
                }
                if let Some(items) = term.get("purposes") {
                    if !contains(items, key(&e["purpose"])?)? {
                        continue;
                    }
                }
                if let Some(field) = term.get("match") {
                    let field = key(field)?;
                    if e[field] != self.grants[subject]["choices"][field] {
                        continue;
                    }
                }
                if let Some(die) = term.get("die") {
                    dice.push(num(die)?);
                }
                adv |= term["mode"] == "advantage";
                dis |= term["mode"] == "disadvantage";
            }
        }
        let faces = list(&e["bonus"])?;
        check(faces.len() == dice.len())?;
        let mut extra = 0u32;
        for (f, max) in faces.iter().zip(dice) {
            let roll = num(f)?;
            check((1..=max).contains(&roll))?;
            extra = extra.checked_add(roll).ok_or(InvalidRequest)?;
        }
        contest(e, adv, dis, extra)
    }

    fn damage(&mut self, e: &Value, target: &str) -> Result<Value> {
        let kind = key(&e["damage_type"])?;
        let original = &mut self.actors[target]["state"];
        check(original["target"] == target)?;
        let mut state = original.clone();
        if self.active.contains(target) && contains(&self.grants[target]["resistance"], kind)? {
            state["defenses"]
                .as_array_mut()
                .ok_or(InvalidRequest)?
                .push(json!({"source":self.source,"damage_type":kind,"kind":"resistance"}));
        }
        let receipt = self
            .policy
            .allocate(unpack(&state)?, kind, num(&e["incoming"])?)?;
        // Never persist the projected defense into the underlying actor.
        original["temporary"] = json!(receipt.temporary);
        original["hp"] = json!(receipt.hp);
        Ok(json!(receipt))
    }

    fn offer(&mut self, e: &Value, who: &str) -> Result<Value> {
        let modifier: i32 = unpack(&self.q["grant"]["casting_modifier"])?;
        let amount = u64::try_from(modifier).map_err(|_| InvalidRequest)?;
        let current = &mut self.actors[who]["state"]["temporary"];
        let old = u64::from(num(current)?);
        let choice = if old == 0 {
            check(e.get("choice").is_none())?;
            "take_new"
        } else {
            key(&e["choice"])?
        };
        let next = replacement(old, amount, choice)?;
        *current = json!(next);
        Ok(json!({"old":old,"offer":amount,"temporary":next}))
    }

    pub(super) fn observe(&mut self, e: &Value) -> Result<Value> {
        let who = key(&e["actor"])?;
        let kind = key(&e["kind"])?;
        let target = if matches!(kind, "damage" | "attack" | "casts_spell" | "ability") {
            key(&e["target"])?
        } else {
            e["target"].as_str().unwrap_or(who)
        };
        let condition = &self.spec["condition"];
        if self.active.contains(who) && target == self.caster && condition.is_object() {
            let blocked = match kind {
                "attack" => contains(&condition["prohibit"], "attack")?,
                "casts_spell" => contains(&condition["prohibit"], "magical")?,
                "ability" => {
                    (flag(&e["damaging"])? && contains(&condition["prohibit"], "damaging")?)
                        || (flag(&e["magical"])? && contains(&condition["prohibit"], "magical")?)
                }
                _ => false,
            };
            if blocked {
                return Ok(json!({"prohibited":true}));
            }
        }
        let mut result = match kind {
            "attack" | "check" | "save" => self.roll(e, kind, who, target)?,
            "damage" => self.damage(e, target)?,
            "condition" => {
                let label = key(&e["condition"])?;
                let immune = contains(&self.actors[target]["immunities"], label)?
                    || (self.active.contains(target)
                        && self.spec.get("immunity").is_some()
                        && contains(&self.spec["immunity"], label)?);
                let mut current: Set<String> = unpack(&self.actors[target]["conditions"])?;
                if !immune {
                    current.insert(label.into());
                }
                self.actors[target]["conditions"] = json!(current);
                json!({"immune":immune})
            }
            "ability" | "casts_spell" => json!({"prohibited":false}),
            "turn_start" | "turn_end" | "elapse" => Value::Null,
            _ => return Err(InvalidRequest),
        };
        let mut offered = false;
        if let Some(terms) = self.spec.get("subscriptions") {
            for rule in list(terms)? {
                if rule["event"] != kind {
                    continue;
                }
                let id = match key(&rule["role"])? {
                    "actor" => who,
                    "target" => target,
                    _ => return Err(InvalidArtifact),
                };
                if !self.active.contains(id) {
                    continue;
                }
                if rule["offer"] == "casting_modifier" {
                    result = self.offer(e, id)?;
                    offered = true;
                } else if rule["release"] == "recipient" && kind == "damage" {
                    let side = if who == self.caster {
                        "caster"
                    } else if contains(&self.q["allies"], who)? {
                        "ally"
                    } else {
                        "other"
                    };
                    if contains(&rule["from_roles"], side)?
                        && result["taken"].as_u64().ok_or(InvalidRequest)? > 0
                    {
                        self.release(id);
                    }
                } else {
                    return Err(InvalidArtifact);
                }
            }
        }
        check(offered || e.get("choice").is_none())?;
        Ok(result)
    }
}
