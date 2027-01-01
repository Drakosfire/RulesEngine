//! Action factory for an already reviewed inventory occurrence. Only the
//! installation provides executable programs. A host supplies facts, not effects.
use super::*;
use crate::action_factory::Session;
use linked::interaction::offer;
mod immediate;
mod interventions;
mod modifiers;
pub struct Factory(Value);

impl Factory {
    pub fn admit(raw: &str) -> Result<Self> {
        let data: Value = serde_json::from_str(raw).map_err(|_| InvalidArtifact)?;
        check(
            data.get("interventions").is_none()
                && data.get("immediate").is_none()
                && data["programs"].as_object().is_some_and(|ps| {
                    ps.values()
                        .all(|p| p["ports"]["offer"].get("settlement_bonus").is_none())
                }),
        )?;
        let entries = data["bindings"].as_object().ok_or(InvalidArtifact)?;
        check(!entries.is_empty())?;
        for v in entries.values() {
            let k = key(&v["program"])?;
            let p = &data["programs"][k];
            check(
                p["schema"] == "h4.action/1"
                    && list(&p["held"])?.is_empty()
                    && key(&data["proof"][k])?.len() == 64,
            )?;
            if let Some(w) = v.get("weapon") {
                check(p["ports"]["offer"]["weapons"][key(w)?].is_object())?;
            } else {
                check(p["ports"]["item"].is_object())?;
            }
        }
        modifiers::validate(&data)?;
        Ok(Self(data))
    }

    pub fn resolve(&self, life: &Life, policy: &Policy, mut input: Value) -> Result<Value> {
        let answers = list(&input["answers"])?.to_vec();
        input
            .as_object_mut()
            .ok_or(InvalidRequest)?
            .remove("answers");
        let mut s = Session {
            context: hash(&input),
            answers: answers.into_iter(),
            pending: None,
        };
        let x = self.advance(life, policy, &mut s, input)?;
        check(s.answers.next().is_none())?;
        Ok(x)
    }
    fn advance(
        &self,
        life: &Life,
        policy: &Policy,
        s: &mut Session,
        mut x: Value,
    ) -> Result<Value> {
        if x["intent"] == "immediate" {
            check(x.get("intervention").is_none())?;
            return self.immediate(life, policy, s, x);
        }
        check(x.get("intervention").is_none() || x["intent"] == "attack")?;
        let b = &self.0["bindings"][key(&x["definition"])?];
        let program = key(&b["program"])?;
        let p = &self.0["programs"][program];
        let item = &p["ports"]["item"];
        if x["intent"] == "observe" {
            let mut light = item["light"].clone();
            check(light.is_object() && x["lit"] == true)?;
            if light["shape"] == "cone" {
                check(x["inside"] == true)?;
            }
            if x["lowered"] == true {
                light["feet"] = json!(num(&light["lowered"])?);
                light["additional_dim"] = json!(0);
                light["band"] = json!("dim");
            }
            return Ok(json!({"status":"source","light":light}));
        }
        let q = &mut x["snapshot"].take();
        let a = key(&q["owner"])?.to_string();
        let target = key(&x["target"])?;
        let slot = key(&x["slot"])?;
        let actor = &q["actors"][&a];
        let stock = &q["ledger"]["stock"][&a];
        let obs = &q["targets"][target];
        check(
            q["recipient"] == a
                && q["ledger"]["owner"] == a
                && q["ledger"]["turn"] == q["turn"]
                && actor["can_act"] == true
                && actor["actor"]["dead"] != true
                && num(&actor["state"]["hp"])? > 0
                && q["revision"] == q["expected"]
                && q["revision"] == q["ledger"]["revision"]
                && q["cursor"] == q["ledger"]["cursor"]
                && !list(&q["ledger"]["resolved"])?.contains(&q["event"])
                && key(&q["event"]).is_ok()
                && obs["eligible"] == true
                && stock["ready"][slot] == true
                && num(&stock["quantity"][slot])? > 0
                && list(&q["sources"])?.is_empty(),
        )?;
        if x["intent"] == "restore" {
            let r = &item["recovery"];
            let action = key(&r["action"])?;
            let spec = &r["amounts"][key(&x["grade"])?];
            let mut state: State = unpack(&q["actors"][target]["state"])?;
            let mut body: Actor = unpack(&q["actors"][target]["actor"])?;
            body.check(state.hp, state.maximum, &life.rules)?;
            check(
                !body.dead
                    && state.target == target
                    && (a == target || num(&obs["feet"])? <= num(&r["feet"])?)
                    && r["reset"] == true
                    && r["wake"] == true
                    && q["ledger"]["available"][action] == true,
            )?;
            let left = num(&stock["quantity"][slot])?
                .checked_sub(num(&r["cost"])?)
                .ok_or(InvalidRequest)?;
            let dice = num(&spec["dice"])?;
            let sides = num(&spec["sides"])?;
            let Some(faces)=s.ask(json!({"kind":"recovery","pools":[{"dice":dice,"sides":sides}],"flat":spec["flat"]}))? else{return s.pending()};
            let amount = pool(&faces, dice, sides)?
                .checked_add(num(&spec["flat"])?)
                .ok_or(InvalidRequest)?;
            let gain = restored_hp(state.hp, state.maximum, amount);
            state.hp += gain;
            if gain > 0 {
                body.reset(false)
            }
            let mut ledger = q["ledger"].clone();
            ledger["stock"][&a]["quantity"][slot] = json!(left);
            ledger["available"][action] = json!(false);
            ledger["resolved"]
                .as_array_mut()
                .ok_or(InvalidRequest)?
                .push(q["event"].clone());
            return Ok(
                json!({"status":"settled","ledger":ledger,"restored":gain,"lost":amount-gain,
               "after":{"state":state,"actor":body,"life":body.view(state.hp,state.maximum,state.temporary,&life.rules)}}),
            );
        }
        check(
            x["intent"] == "attack"
                && a != target
                && actor["equipment"]["choices"][slot]["item"] == b["weapon"]
                && q.get("response").is_none()
                && q.get("strike").is_none(),
        )?;
        let mut offer = p.clone();
        let t = &mut offer["ports"]["offer"];
        let w = &t["weapons"][key(&b["weapon"])?];
        let mode = key(&x["mode"])?;
        let ranged = mode != "melee";
        let heavy = list(&w["traits"])?.iter().any(|v| v == "Heavy")
            && num(&actor["equipment"]["scores"]
                [key(&t["rules"]["heavy"]["score_by_category"][key(&w["delivery"])?])?])?
                < num(&t["rules"]["heavy"]["minimum_score"])?;
        let dis = unpack::<bool>(&obs["disadvantage"])?
            || heavy
            || (ranged && num(&obs["feet"])? > num(&w["range"])?);
        let n = if dis == unpack::<bool>(&obs["advantage"])? {
            1
        } else {
            2
        };
        let spec = if mode == "melee" && x["hands"] == 2 && w["alternate"].is_object() {
            &w["alternate"]
        } else {
            w
        };
        let base = spec.clone();
        let mastered = actor["equipment"]["choices"][slot]["mastered"] == true;
        if mastered {
            let effect = &t["effects"][key(&w["mastery"])?];
            check(
                actor["equipment"]["choices"][slot]["trained"] == true
                    && (effect["requires_light_extra_attack"] == true
                        || effect["maximum_rolls"] == 1
                            && matches!(
                                effect["mode"].as_str(),
                                Some("advantage" | "disadvantage")
                            )),
            )?;
        }
        if let Some(extra) = x.get("extra") {
            check(
                (1..=10).contains(&num(&extra["dice"])?)
                    && matches!(num(&extra["sides"])?, 4 | 6 | 8 | 10 | 12)
                    && extra["kind"] == w["kind"],
            )?;
            t["on_hit"] = extra.clone();
        }
        q["grant"] = json!({"actor":a,"revision":q["revision"],"action":program,"eligible":true});
        q["strike"] = json!({"target":target,"kind":"weapon","mode":mode,"weapon":slot,"hands":x["hands"],"faces":vec![1;n]});
        if mastered {
            q["strike"]["mastery"] = json!(true);
        }
        if x["followup"] == true {
            q["strike"]["extra"] = json!("light");
        }
        let probe = |q: &Value| offer::probe((life, policy), t, q, &self.0["programs"]);
        probe(q)?;
        let Some(roll) = s.ask(json!({"kind":"attack","pools":[{"dice":n,"sides":20}]}))? else {
            return s.pending();
        };
        q["strike"]["faces"] = roll;
        let mut outcome = probe(q)?;
        let adjustment = self.adjust(s, &x, q, t, &outcome)?;
        if s.pending.is_some() {
            return s.pending();
        }
        if let Some(trace) = &adjustment {
            outcome = offer::probe((life, policy), t, q, &self.0["programs"])?;
            check(outcome["roll"]["total"] == trace["total"])?;
        }
        if outcome["landed"] == true {
            let repeat = if outcome["critical"] == true {
                num(&t["multiplier"])?
            } else {
                1
            };
            let mut pools = Vec::new();
            for (label, d) in [("base", &base), ("paid", &t["on_hit"])] {
                if d.is_object() && d.get("fixed").is_none() {
                    pools.push(json!({"key":label,"dice":num(&d["dice"])?.checked_mul(repeat).ok_or(InvalidRequest)?,"sides":d["sides"]}));
                }
            }
            let mut damage = json!({});
            if !pools.is_empty() {
                let mut request =
                    json!({"kind":"damage","pools":pools,"critical":outcome["critical"]});
                if let Some(trace) = &adjustment {
                    request["adjustment"] = trace.clone();
                }
                let Some(v) = s.ask(request)? else {
                    return s.pending();
                };
                let mut values = list(&v)?.iter();
                for pool in pools {
                    damage[key(&pool["key"])?] = json!(values
                        .by_ref()
                        .take(num(&pool["dice"])? as usize)
                        .collect::<Vec<_>>());
                }
                check(values.next().is_none())?;
            }
            q["strike"]["damage"] = damage;
        }
        let mut result = offer::execute(
            (life, policy),
            "installed",
            program,
            &offer,
            q,
            &self.0["programs"],
        )?;
        if let Some(trace) = adjustment {
            check(result["strike"]["roll"]["total"] == trace["total"])?;
            result["intervention"] = trace;
        }
        Ok(result)
    }
}
