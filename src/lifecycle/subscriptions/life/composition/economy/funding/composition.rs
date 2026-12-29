//! A price authorizes one program. The trusted host binds the observed sheet,
//! actors and occurrence. No program or payable amount comes from a request.
use super::*;

pub(super) fn validate(effect: &Value) -> Result<()> {
    match key(&effect["kind"])? {
        "bundle" => {
            let steps = list(&effect["effects"])?;
            let mut seen = Keys::new();
            check(!steps.is_empty())?;
            for step in steps {
                let kind = key(&step["kind"])?;
                check(seen.insert(kind))?;
                match kind {
                    "standard" => check(step["form"] == "extend")?,
                    "temporary" => check(
                        (1..=999999).contains(&num(&step["amount"])?)
                            && step["choices"] == json!(["keep_old", "take_new"])
                            && step["until"] == json!(["depletion", "finish_long_rest"]),
                    )?,
                    _ => return Err(InvalidArtifact),
                }
            }
        }
        "program" => {
            let p = &effect["program"];
            check(
                p["schema"] == "h4.action/1"
                    && list(&p["held"])?.is_empty()
                    && p["ports"].as_object().is_some_and(|x| x.len() == 1)
                    && num(&p["level"])? <= 1
                    && p["price"] == p["level"]
                    && p.get("material").is_none()
                    && p["window"].is_null(),
            )?;
        }
        _ => return Err(InvalidArtifact),
    }
    Ok(())
}

fn together(
    effect: &Value,
    facts: &Value,
    standard: &standard::Standard,
    life: &Life,
    policy: &crate::damage::allocation::Policy,
) -> Result<Value> {
    let mut changes = json!({});
    for step in list(&effect["effects"])? {
        match key(&step["kind"])? {
            "standard" => {
                let result = standard.evaluate(
                    life,
                    policy,
                    json!({"form":step["form"],"facts":facts["movement"]}),
                )?;
                changes["standard"] = result["result"].clone();
            }
            "temporary" => {
                let old = num(&facts["temporary"])?;
                let amount = num(&step["amount"])?;
                let choice = if old == 0 {
                    check(facts["replace"].is_null())?;
                    "take_new"
                } else {
                    key(&facts["replace"])?
                };
                check(list(&step["choices"])?.contains(&json!(choice)))?;
                changes["temporary"] = json!(crate::action_factory::temporary::replacement(
                    old.into(),
                    amount.into(),
                    choice
                )?);
            }
            _ => return Err(InvalidArtifact),
        }
    }
    Ok(changes)
}

// Initial and subsequent events share the same subscriber and damage allocation.
fn subscription(
    life: &Life,
    policy: &crate::damage::allocation::Policy,
    p: &Value,
    q: &Value,
    tier: u32,
) -> Result<Value> {
    let caster = key(&q["caster"])?;
    let target = key(&q["target"])?;
    let source = key(&q["cast"])?;
    let terms = &p["ports"]["subscriptions"];
    let event = &q["event"];
    let request = json!({"cast":source,"caster":caster,"target":target,"slot":tier,"actors":q["actors"],"turn":0,"start":0,
        "distance":q["distance"],"visible":q["visible"],"selected":[],"events":[]});
    if !event.is_null() {
        let mut receipt = linked::resume(
            life,
            policy,
            p,
            &request,
            event,
            num(&q["elapsed"])?,
            q["dropped"] == true,
        )?;
        // Recompute from the pre-hit actor. A rider and its base are one hit,
        // even when the base damage alone would drop the target.
        if let Some(base) = q.get("base") {
            check(event["kind"] == "attack" && event["target"] == target && event["hit"] == true)?;
            let added = num(&receipt["result"]["damage"]["amount"])?;
            let kind = key(&base["kind"])?;
            let incoming = num(&base["incoming"])?;
            let sum = incoming.checked_add(added).ok_or(InvalidRequest)?;
            let mut amounts = std::collections::BTreeMap::from([(kind.to_owned(), incoming)]);
            *amounts
                .entry(key(&terms["hit"]["pool"]["kind"])?.to_owned())
                .or_default() += added;
            let mut data = q["actors"][target].clone();
            let state: State = unpack(&data["state"])?;
            check(state.target == target)?;
            let mut a: Actor = unpack(&data["actor"])?;
            a.check(state.hp, state.maximum, &life.rules)?;
            check(!a.dead)?;
            let h = policy.mixed(state, kind, &amounts)?;
            receipt["result"]["combined"] = settle_impact(
                life,
                &mut data,
                target,
                sum,
                unpack(&event["critical"])?,
                a,
                h,
            )?;
        }
        return Ok(receipt);
    }
    linked::resolve(life, policy, p, &request, terms, &Value::Null)
}

fn resolve(
    life: &Life,
    policy: &crate::damage::allocation::Policy,
    p: &Value,
    q: &Value,
    tier: u32,
) -> Result<Value> {
    let ports = &p["ports"];
    let subs = &ports["subscriptions"];
    if subs["granted"]["kind"] == "mark" {
        return subscription(life, policy, p, q, tier);
    }
    let who = key(&q["target"])?;
    let caster = key(&q["caster"])?;
    let data = &q["actors"][who];
    check(data["state"]["target"] == who && q["event"].is_null())?;
    let mut effect = json!({"rounds":p["duration"]["rounds"],"concentration":p["concentration"]});
    if let Some(r) = subs.get("context") {
        check(
            r["select"]["willing"] == true
                && q["willing"] == true
                && q["unarmored"] == true
                && q["touch"] == true,
        )?;
        let rules = list(&r["rules"])?;
        check(
            rules.len() == 2 && rules[0]["kind"] == "base_ac" && rules[1]["event"] == "don_armor",
        )?;
        let modifier: i32 = unpack(&q["modifier"])?;
        check((-5..=10).contains(&modifier))?;
        effect["armor"] = json!(num(&rules[0]["constant"])? as i64 + i64::from(modifier));
        effect["release"] = rules[1]["event"].clone();
    } else if let Some(light) = subs.get("light") {
        check(
            q["touch"] == true
                && q["unattended"] == true
                && light["origin"] == "object"
                && list(&light["sizes"])?.contains(&q["size"])
                && !key(&q["object"])?.is_empty(),
        )?;
        effect["light"] = light.clone();
        effect["object"] = q["object"].clone();
    } else if let Some(a) = ports["automatic"].get("contributions") {
        check(
            q["willing"] == true
                && q["touch"] == true
                && list(&a["choices"]["skill"])?.contains(&q["skill"]),
        )?;
        effect["skill"] = q["skill"].clone();
        effect["roll"] = a["rolls"][0].clone();
    } else {
        check(num(&q["distance"])? <= num(&p["feet"])?)?;
        let mut actor = data.clone();
        let mut out = json!({"target":who,"hit":false});
        let (step, success, crit) = if let Some(a) = ports.get("attack") {
            check(who != caster && a["entry"]["count"] == 1)?;
            let face = num(&q["face"])?;
            let bonus: i32 = unpack(&q["attack"])?;
            check((1..=20).contains(&face) && (-10..=50).contains(&bonus))?;
            let mut roll = json!({"face":face,"success":i64::from(face)+i64::from(bonus)>=i64::from(num(&data["ac"])?)});
            let (success, crit) = resolve_face(&a["entry"], &mut roll)?;
            if success && a["next"].is_object() {
                out["next"] = a["next"].clone();
            }
            (a, success, crit)
        } else {
            let a = &ports["save"];
            check(
                a["entry"]["direct"]["visible"] == true
                    && q["visible"] == true
                    && a["pool"]["divisor"].is_null(),
            )?;
            let total: i32 = unpack(&q["total"])?;
            (a, i64::from(total) < i64::from(num(&q["dc"])?), false)
        };
        let dice = &step["pool"];
        out["hit"] = json!(success);
        out["critical"] = json!(crit);
        if success {
            let count = actions::quantity(dice, p, &json!({"slot":tier,"level":q["level"]}))?
                .checked_mul(if crit {
                    num(&step["entry"]["critical"])?
                } else {
                    1
                })
                .ok_or(InvalidRequest)?;
            if q["dice"].is_null() {
                return Ok(json!({"ask":{"count":count,"sides":dice["sides"],"critical":crit}}));
            }
            let amount = pool(&q["dice"], count, num(&dice["sides"])?)?;
            out["impact"] = impact(life, policy, &mut actor, who, dice, amount, crit)?;
        } else {
            check(q["dice"].is_null())?
        }
        return Ok(out);
    }
    Ok(effect)
}

impl Funding {
    pub fn evaluate(
        &self,
        life: &Life,
        policy: &crate::damage::allocation::Policy,
        standard: &standard::Standard,
        mut input: Value,
    ) -> Result<Value> {
        let id = key(&input["choice"])?;
        let choice = self.choices.get(id).ok_or(InvalidRequest)?;
        let effect = &choice.effect;
        let facts = input
            .as_object_mut()
            .ok_or(InvalidRequest)?
            .remove("facts")
            .ok_or(InvalidRequest)?;
        let p = &effect["program"];
        if !facts["event"].is_null() {
            // A continuation is tied to a saved source by the host. It can never bill the cast again.
            check(
                p["ports"]["subscriptions"]["granted"]["kind"] == "mark"
                    && input.as_object().unwrap().len() == 1,
            )?;
            return subscription(life, policy, p, &facts, num(&p["level"])?);
        }
        let mut receipt = self.quote(input)?;
        let result = match key(&effect["kind"])? {
            "program" => {
                let tier = num(&p["level"])?;
                receipt["effective_level"] = json!(tier);
                resolve(life, policy, p, &facts, tier)?
            }
            "bundle" => together(effect, &facts, standard, life, policy)?,
            _ => return Err(InvalidRequest),
        };
        if result["ask"].is_object() {
            return Ok(result);
        }
        receipt["result"] = result;
        Ok(receipt)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn release_rejects_unknown_or_duplicate_mutations() {
        let t = json!({"kind":"standard","form":"extend"});
        assert!(validate(&json!({"kind":"bundle","effects":[t,t]})).is_err());
        assert!(validate(&json!({"kind":"bundle","effects":[{"kind":"unpriced"}]})).is_err());
        assert!(validate(
            &json!({"kind":"program","program":{"schema":"h4.action/1","held":["unresolved"]}})
        )
        .is_err());
    }
    #[test]
    fn level_and_debit_are_separate() {
        let row = json!({"action":"x","operation":"slotless","sources":["s"],"label":"A","pool":"r","turns":0,"units":1,"effect":{"kind":"program","program":{"schema":"h4.action/1","price":1,"level":1,"held":[],"ports":{"attack":{}}}}});
        let p = json!({"schema":"h4.action/1","held":[],"proof":"a".repeat(64),"ports":{"funding":{"accounts":{"r":{"capacity":2,"label":"r","recover":{"scene":"full"}}},"choices":{"c":row}}}});
        let f = Funding::install(&json!({"digest":hash(&p),"program":p}).to_string()).unwrap();
        let q = json!({"sources":["s"],"balances":{"r":1},"choice":"c"});
        assert_eq!(f.quote(q.clone()).unwrap()["changes"], json!({"r":0}));
        assert!(f.project(q).is_err());
    }
}
