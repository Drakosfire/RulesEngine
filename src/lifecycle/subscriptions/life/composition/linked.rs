//! Source-owned contributions. Observations identify occurrences, never consequences.
use super::*;
mod granted;
pub(super) mod interaction;
mod lighting;

struct Source<'a> {
    life: &'a Life,
    policy: &'a Policy,
    q: &'a Value,
    p: &'a Value,
    terms: &'a Value,
    actors: Value,
    active: bool,
    grant: Value,
    spent: Set<(u32, String)>,
}

fn flag(v: &Value) -> Result<bool> {
    v.as_bool().ok_or(InvalidRequest)
}
fn check_roll(q: &Value, roll: &Value, ability: &Value, adv: bool) -> Result<bool> {
    check(roll["ability"] == *ability)?;
    let total = contributions::contest(roll, adv, false, 0)?["total"]
        .as_i64()
        .ok_or(InvalidRequest)?;
    saved(&roll["ability"], ability, total, num(&q["grant"]["dc"])?)
}

impl Source<'_> {
    fn cost(&mut self, e: &Value, actor: &str, action: &Value) -> Result<()> {
        let turn = num(&e["turn"])?;
        check(
            e["owner"] == actor
                && e["actor"] == actor
                && e["action"] == *action
                && e["available"] == true
                && e["can_act"] == true
                && self
                    .spent
                    .insert((turn, format!("{}/{}", actor, key(action)?))),
        )
    }
    fn additional(&mut self, e: &Value, hit: &Value, kind: &Value) -> Result<Value> {
        let who = key(&e["target"])?;
        check(self.actors[who].is_object())?;
        let critical = flag(&e["critical"])?;
        let success = flag(&e["hit"])?;
        check(!critical || success)?;
        if e["actor"] != self.q["caster"]
            || !success
            || (hit["when"] == "attack" && !list(&hit["attacks"])?.contains(kind))
        {
            check(e.get("dice").is_none())?;
            return Ok(json!({"applied":false}));
        }
        let pool_spec = &hit["pool"];
        let mut count = actions::quantity(pool_spec, self.p, self.q)?;
        if let Some(b) = hit.get("bonus") {
            let ty = &self.actors[who]["type"];
            key(ty)?;
            if list(&b["types"])?.contains(ty) {
                count = count.checked_add(num(&b["count"])?).ok_or(InvalidRequest)?;
            }
        }
        if critical {
            count = count
                .checked_mul(num(&hit["critical"])?)
                .ok_or(InvalidRequest)?;
        }
        let amount = pool(&e["dice"], count, num(&pool_spec["sides"])?)?;
        let damage = impact(
            self.life,
            self.policy,
            &mut self.actors[who],
            who,
            pool_spec,
            amount,
            critical,
        )?;
        Ok(json!({"attack":key(&e["id"])?,"critical":critical,"damage":damage}))
    }

    fn start(&mut self) -> Result<Value> {
        let q = self.q;
        if let Some(rule) = self.terms.get("granted") {
            return self.issue(rule);
        }
        let hit = &self.terms["hit"];
        if hit["when"] == "trigger" {
            let e = &q["casting"]["previous"];
            check(
                q["activation"].is_null()
                    && self.p["activation"][key(&q["casting"]["mode"])?]["after"] == "hit"
                    && e["actor"] == q["caster"]
                    && e["target"] == q["target"]
                    && e["hit"] == true,
            )?;
            if let Some(s) = hit.get("save") {
                let a = &self.actors[key(&e["target"])?];
                let size = key(&a["size"])?;
                check(
                    matches!(
                        size,
                        "Tiny" | "Small" | "Medium" | "Large" | "Huge" | "Gargantuan"
                    ) && e.get("dice").is_none(),
                )?;
                let adv = list(&s["sizes"])?.contains(&a["size"]);
                let passed = check_roll(q, &e["save"], &s["ability"], adv)?;
                self.active = !(passed || list(&a["immunities"])?.contains(&s["condition"]));
                return Ok(json!({"attack":key(&e["id"])?,"passed":passed,"granted":self.active}));
            }
            return self.additional(e, hit, &e["kind"]);
        }
        check(
            hit["when"] == "attack"
                && q["target"] == q["caster"]
                && q["casting"].get("previous").is_none(),
        )?;
        Ok(Value::Null)
    }

    fn observe(&mut self, e: &Value) -> Result<Value> {
        let q = self.q;
        let who = key(&e["actor"])?;
        check(self.actors[who].is_object())?;
        if let Some(rule) = self.terms.get("granted") {
            if !matches!(key(&e["kind"])?, "release" | "focus_lost") {
                return self.use_grant(rule, e);
            }
        }
        match key(&e["kind"])? {
            "release" => {
                check(e["actor"] == q["caster"])?;
                self.active = false;
                Ok(Value::Null)
            }
            "focus_lost" => {
                check(self.p["concentration"] == true && e["actor"] == q["caster"])?;
                self.active = false;
                Ok(Value::Null)
            }
            "attack" => {
                let k = &e["delivery"];
                check(
                    matches!(key(k)?, "weapon" | "melee_weapon" | "unarmed" | "spell")
                        && self.terms["hit"]["when"] == "attack",
                )?;
                self.additional(e, &self.terms["hit"], k)
            }
            "escape" => {
                let rule = &self.terms["escape"];
                check(
                    rule.is_object() && (e["actor"] == q["target"] || e["within_reach"] == true),
                )?;
                self.cost(e, who, &rule["action"])?;
                self.active = !check_roll(q, &e["check"], &rule["skill"], false)?;
                Ok(json!({"escaped":!self.active}))
            }
            "roll" => {
                let condition = &self.terms["hit"]["save"];
                check(condition.is_object())?;
                let incoming = e["target"] == q["target"];
                let outgoing = e["actor"] == q["target"];
                let (a, d) = match key(&e["roll_kind"])? {
                    "attack" => (incoming, outgoing),
                    "save" => (
                        false,
                        outgoing
                            && list(&condition["grant"]["disadvantage_saves"])?
                                .contains(&e["roll"]["ability"]),
                    ),
                    _ => return Err(InvalidRequest),
                };
                contributions::contest(&e["roll"], a, d, 0)
            }
            "turn_start" => {
                let s = &self.terms["turn_start"];
                check(
                    s.is_object()
                        && e["actor"] == q["target"]
                        && e["owner"] == who
                        && self.spent.insert((num(&e["turn"])?, "start".into())),
                )?;
                let amount = outcomes::roll(self.p, q, &s["pool"], &e["dice"])?;
                let damage = impact(
                    self.life,
                    self.policy,
                    &mut self.actors[who],
                    who,
                    &s["pool"],
                    amount,
                    false,
                )?;
                if s.get("release").is_none() {
                    check(e.get("save").is_none())?;
                    return Ok(json!({"damage":damage}));
                }
                let passed = check_roll(q, &e["save"], &s["release"], false)?;
                self.active = !passed;
                Ok(json!({"damage":damage,"passed":passed}))
            }
            _ => Err(InvalidRequest),
        }
    }
}

pub(super) fn resolve(
    life: &Life,
    policy: &Policy,
    p: &Value,
    q: &Value,
    terms: &Value,
    programs: &Value,
) -> Result<Value> {
    let source = key(&q["cast"])?;
    let caster = key(&q["caster"])?;
    check(q["actors"][caster].is_object() && list(&q["selected"])?.is_empty())?;
    let start = num(&q["start"])?;
    let mut cursor = events::Cursor::new(start);
    let expiry = start
        .checked_add(granted::duration(p, q, terms)?)
        .ok_or(InvalidRequest)?;
    if interaction::applies(terms) {
        return interaction::resolve(programs, p, q, cursor, expiry, Some((life, policy)));
    }
    let mut state = Source {
        life,
        policy,
        p,
        q,
        terms,
        actors: q["actors"].clone(),
        active: expiry > start,
        grant: Value::Null,
        spent: Set::new(),
    };
    let permanent = p["duration"]["until_dispelled"] == true;
    state.active |= permanent;
    let initial = if terms["hit"].is_object() || terms["granted"].is_object() {
        state.start()?
    } else {
        Value::Null
    };
    let mut lights = terms
        .get("light")
        .map(|rule| lighting::Scene::bind(q, p, rule))
        .transpose()?;
    let mut trace = vec![];
    let mut turn = num(&q["turn"])?;
    let mut owner = caster;
    for event in list(&q["events"])? {
        check(
            (state.active || (lights.is_some() && event["kind"] == "sense"))
                && event["source"] == source
                && event["id"] != initial["attack"],
        )?;
        let tick = cursor.observe(event)?;
        let at = num(&event["turn"])?;
        let next = key(&event["owner"])?;
        check(at > turn || (at == turn && owner == next))?;
        turn = at;
        owner = next;
        if !permanent && tick >= expiry {
            state.active = false;
            if event["kind"] == "elapse" {
                continue;
            }
            check(lights.is_some() && event["kind"] == "sense")?;
        }
        if let Some(scene) = &mut lights {
            if let Some(v) = scene.apply(event, &mut state.active)? {
                trace.push(v);
                continue;
            }
        }
        trace.push(state.observe(event)?);
    }
    let mut answer = json!({"source":source,"active":state.active,"expiry":expiry,"initial":initial,"trace":trace,"actors":state.actors});
    if terms.get("granted").is_some() {
        answer["grant"] = if state.active {
            state.grant
        } else {
            Value::Null
        };
    }
    let condition = if state.active && terms["hit"]["save"].is_object() {
        json!({"source":source,"target":q["target"],"name":terms["hit"]["save"]["condition"],"grant":terms["hit"]["save"]["grant"]})
    } else {
        Value::Null
    };
    if permanent {
        answer["expiry"] = Value::Null;
    }
    if let Some(scene) = lights {
        answer["illumination"] = scene.result(state.active);
    }
    answer["condition"] = condition;
    Ok(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_uses_ordered_save() {
        let q = json!({"grant":{"dc":14}});
        let r = json!({"ability":"Constitution","faces":[12],"modifier":2,"advantage":false,"disadvantage":false});
        assert!(check_roll(&q, &r, &json!("Constitution"), false).unwrap());
        assert!(check_roll(&q, &r, &json!("Wisdom"), false).is_err());
    }
}

// Restore one server-held subscription from its committed occurrence.
// No synthetic cast, prior damage or price is needed to resume it.
pub(super) fn resume(
    life: &Life,
    policy: &Policy,
    p: &Value,
    q: &Value,
    event: &Value,
    elapsed: u32,
    dropped: bool,
) -> Result<Value> {
    let terms = &p["ports"]["subscriptions"];
    let rule = &terms["granted"];
    let actor = key(&q["caster"])?;
    let target = key(&q["target"])?;
    let duration = granted::duration(p, q, terms)?;
    check(
        rule["kind"] == "mark"
            && elapsed < duration
            && q["actors"][actor].is_object()
            && q["actors"][target].is_object(),
    )?;
    let mut grant = json!({"actor":actor,"action":rule["action"],"target":target,"source":q["cast"],"kind":rule["kind"]});
    if dropped {
        grant["dropped"] = json!(0);
    }
    let mut state = Source {
        life,
        policy,
        p,
        q,
        terms,
        actors: q["actors"].clone(),
        active: true,
        grant,
        spent: Set::new(),
    };
    key(&event["id"])?;
    check(matches!(
        key(&event["kind"])?,
        "activate" | "check" | "attack" | "focus_lost" | "drop"
    ))?;
    let result = state.observe(event)?;
    Ok(json!({"active":state.active,"grant":state.grant,"result":result}))
}
