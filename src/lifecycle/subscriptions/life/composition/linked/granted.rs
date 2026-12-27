//! One grant per source. Later actions consume opportunities, never cast payment.
use super::*;

pub(super) fn duration(p: &Value, q: &Value, terms: &Value) -> Result<u32> {
    if let Some(tiers) = terms["granted"].get("tiers") {
        let slot = num(&q["slot"])?;
        let hours = (1..=slot)
            .rev()
            .find_map(|n| tiers.get(n.to_string()))
            .ok_or(InvalidArtifact)?;
        return num(hours)?.checked_mul(600).ok_or(InvalidArtifact);
    }
    p["duration"]
        .get("rounds")
        .map(num)
        .transpose()
        .map(|v| v.unwrap_or(0))
}

fn selected(actors: &Value, id: &Value) -> Result<()> {
    let who = key(id)?;
    check(actors[who]["state"]["target"] == who && actors[who]["actor"]["scope"] != "object")
}

impl Source<'_> {
    pub(super) fn issue(&mut self, r: &Value) -> Result<Value> {
        let q = self.q;
        let actor = if r["actor"] == "recipient" {
            &q["target"]
        } else {
            &q["caster"]
        };
        selected(&self.actors, actor)?;
        self.grant =
            json!({"source":q["cast"],"actor":actor,"action":r["action"],"kind":r["kind"]});
        if let Some(gp) = self.p.get("equipment") {
            let item = &q["equipment"];
            check(
                item["owner"] == q["caster"]
                    && item["eligible"] == true
                    && item["revision"] == q["revision"]
                    && num(&item["gp"])? >= num(gp)?,
            )?;
            self.grant["equipment"] = json!(key(&item["id"])?);
        }
        match key(&r["kind"])? {
            "ranged" => {
                check(
                    q["target"] == q["caster"]
                        && q["free_hand"] == true
                        && q.get("initial").is_none(),
                )?;
            }
            "cone" => {
                check(
                    q["touch"] == true
                        && q["willing"] == true
                        && list(&r["choices"])?.contains(&q["choice"])
                        && q.get("initial").is_none(),
                )?;
                self.grant["choice"] = q["choice"].clone();
            }
            "point" | "attack" => {
                let origin = &q["origin"];
                check(
                    q["target"] == q["caster"] && num(&origin["feet"])? <= num(&self.p["feet"])?,
                )?;
                self.grant["position"] = json!(key(&origin["id"])?);
                if r["kind"] == "point" {
                    check(origin["visible"] == true && origin["above"] == true)?;
                    self.grant["storm"] =
                        json!(flag(&origin["outdoors"])? & flag(&origin["storm"])?);
                    self.grant["radius"] = r["radius"].clone();
                    self.grant["height"] = r["height"].clone();
                }
            }
            "mark" => {
                selected(&self.actors, &q["target"])?;
                check(
                    q["visible"] == true
                        && num(&q["distance"])? <= num(&self.p["feet"])?
                        && q.get("initial").is_none(),
                )?;
                self.grant["target"] = q["target"].clone();
                if r["ability"] == true {
                    check(matches!(
                        key(&q["choice"])?,
                        "Strength"
                            | "Dexterity"
                            | "Constitution"
                            | "Intelligence"
                            | "Wisdom"
                            | "Charisma"
                    ))?;
                    self.grant["ability"] = q["choice"].clone();
                } else {
                    check(q.get("choice").is_none())?;
                }
            }
            _ => return Err(InvalidArtifact),
        }
        if r["initial"] == true {
            if r["optional"] == true && q.get("initial").is_none() {
                return Ok(Value::Null);
            }
            return self.perform(r, &q["initial"], false);
        }
        Ok(Value::Null)
    }

    pub(super) fn use_grant(&mut self, r: &Value, e: &Value) -> Result<Value> {
        if r["kind"] == "mark" && e["kind"] != "activate" {
            return self.watch_mark(r, e);
        }
        let actor = key(&self.grant["actor"])?.to_owned();
        check(e["kind"] == "activate" && e.get("slot").is_none() && e.get("choice").is_none())?;
        self.cost(e, &actor, &r["action"])?;
        if e["turn"] == self.q["turn"] && self.q["caster"] == actor {
            let m = key(&self.q["casting"]["mode"])?;
            check(self.p["activation"][m]["action"] != r["action"])?;
        }
        self.perform(r, e, true)
    }

    fn perform(&mut self, r: &Value, e: &Value, later: bool) -> Result<Value> {
        if r["kind"] == "mark" {
            let dropped = num(&self.grant["dropped"])?;
            let turn = num(&e["turn"])?;
            check(
                e["target"] != self.grant["target"]
                    && (r["later"] != true || turn > dropped)
                    && (r.get("finding").is_none() || e["visible"] == true)
                    && num(&e["distance"])? <= num(&self.p["feet"])?,
            )?;
            selected(&self.actors, &e["target"])?;
            self.grant["target"] = e["target"].clone();
            self.grant["dropped"] = Value::Null;
            return Ok(self.grant.clone());
        }
        let ranged = r["kind"] == "ranged";
        if r["kind"] == "attack" || ranged {
            if later && !ranged {
                check(
                    num(&e["turn"])? > num(&self.q["turn"])?
                        && e["from"] == self.grant["position"]
                        && num(&e["move"])? <= num(&r["move"])?
                        && (r["visible"] != true || e["visible"] == true),
                )?;
                check((e["position"] == e["from"]) == (e["move"] == 0))?;
                self.grant["position"] = json!(key(&e["position"])?);
            } else {
                check(e.get("move").is_none())?;
            }
            if r["optional"] == true {
                selected(&self.actors, &e["target"])?;
            }
            let id = key(&e["target"])?;
            check(num(&e["distance"])? <= num(&r["reach"])?)?;
            let mut roll = contributions::contest(&e["attack"], false, false, 0)?;
            roll["success"] = json!(
                roll["total"].as_i64().ok_or(InvalidRequest)?
                    >= i64::from(num(&self.actors[id]["ac"])?)
            );
            let (hit, critical) = resolve_face(r, &mut roll)?;
            let mut out =
                json!({"who":id,"hit":hit,"critical":critical,"position":self.grant["position"]});
            if hit {
                let d = &r["pool"];
                let n = if ranged {
                    let level = num(&self.q["level"])?;
                    check((1..=20).contains(&level))?;
                    num((1..=level)
                        .rev()
                        .find_map(|i| d["tiers"].get(i.to_string()))
                        .ok_or(InvalidArtifact)?)?
                } else {
                    actions::quantity(d, self.p, self.q)?
                }
                .checked_mul(if critical { num(&r["critical"])? } else { 1 })
                .ok_or(InvalidRequest)?;
                let raw = pool(&e["dice"], n, num(&d["sides"])?)?;
                let modifier: i32 = if ranged {
                    0
                } else {
                    unpack(&self.q["grant"]["casting_modifier"])?
                };
                let amount = (i64::from(raw) + i64::from(modifier)).max(0) as u32;
                out["damage"] = impact(
                    self.life,
                    self.policy,
                    &mut self.actors[id],
                    id,
                    d,
                    amount,
                    critical,
                )?;
            } else {
                check(e.get("dice").is_none())?;
            }
            return Ok(out);
        }
        let mut d = r["pool"].clone();
        if r["kind"] == "point" {
            check(
                e["origin"] == self.grant["position"] && e["visible"] == true && e["under"] == true,
            )?;
            key(&e["point"])?;
        } else {
            check(e["origin"] == self.grant["actor"])?;
            d["kind"] = self.grant["choice"].clone();
        }
        let mut n = actions::quantity(&d, self.p, self.q)?;
        if self.grant["storm"] == true {
            n = n.checked_add(num(&r["storm"])?).ok_or(InvalidRequest)?;
        }
        let selected_rows = list(&e["subjects"])?;
        let amount = if selected_rows.is_empty() {
            check(e.get("dice").is_none())?;
            0
        } else {
            pool(&e["dice"], n, num(&d["sides"])?)?
        };
        let mut results = json!({});
        for row in selected_rows {
            let id = key(&row["actor"])?;
            selected(&self.actors, &row["actor"])?;
            check(
                results.get(id).is_none()
                    && num(&row["distance"])? <= num(&r["size"])?
                    && row["inside"] == true,
            )?;
            let passed = check_roll(self.q, &row["save"], &r["save"], false)?;
            let receipt = impact(
                self.life,
                self.policy,
                &mut self.actors[id],
                id,
                &d,
                if passed { amount / 2 } else { amount },
                false,
            )?;
            if self.q["caster"] == id
                && (receipt["life"]["incapacitated"] == true || receipt["life"]["dead"] == true)
            {
                self.active = false;
            }
            results[id] = json!({"passed":passed,"damage":receipt});
        }
        Ok(json!({"raw":amount,"type":d["kind"],"subjects":results,"point":e["point"]}))
    }

    fn watch_mark(&mut self, r: &Value, e: &Value) -> Result<Value> {
        let id = key(&self.grant["target"])?.to_owned();
        match key(&e["kind"])? {
            "drop" => {
                check(
                    e["actor"] == id
                        && num(&e["before"])? > 0
                        && e["hp"] == 0
                        && self.grant["dropped"].is_null(),
                )?;
                self.grant["dropped"] = e["turn"].clone();
                Ok(Value::Null)
            }
            "attack" => {
                if e["target"] != id {
                    check(e.get("dice").is_none())?;
                    return Ok(json!({"applied":false}));
                }
                let result = self.additional(e, &self.terms["hit"], &e["delivery"])?;
                if result["damage"]["allocation"]["hp"] == 0 && self.grant["dropped"].is_null() {
                    self.grant["dropped"] = e["turn"].clone();
                }
                Ok(result)
            }
            "check" => {
                let adv = r.get("finding").is_some()
                    && e["actor"] == self.q["caster"]
                    && e["finding"] == id
                    && list(&r["finding"])?.contains(&e["skill"]);
                let dis = r["ability"] == true
                    && e["actor"] == id
                    && e["ability"] == self.grant["ability"];
                contributions::contest(&e["roll"], adv, dis, 0)
            }
            _ => Err(InvalidRequest),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tiers_choose_the_highest_applicable_slot() {
        let terms = json!({"granted":{"tiers":{"1":1,"3":8,"5":24}}});
        assert_eq!(
            duration(&Value::Null, &json!({"slot":4}), &terms).unwrap(),
            4800
        );
        assert!(duration(&Value::Null, &json!({"slot":0}), &terms).is_err());
    }
}
