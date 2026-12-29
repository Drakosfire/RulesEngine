//! Translate an installed reaction offer into the ordinary manual dice session.
//! All probes operate on copies. Only the common offer settles the action.
use super::*;

impl Factory {
    pub fn with_immediate(mut self, raw: &str) -> Result<Self> {
        let data: Value = serde_json::from_str(raw).map_err(|_| InvalidArtifact)?;
        let entries = data["grants"].as_object().ok_or(InvalidArtifact)?;
        check(!entries.is_empty())?;
        let programs = self.0["programs"].as_object_mut().ok_or(InvalidArtifact)?;
        let attack = programs
            .iter()
            .find(|(_, p)| p["ports"]["offer"]["action"] == "Attack" && hash(p) == data["attack"])
            .map(|(id, _)| id.clone())
            .ok_or(InvalidArtifact)?;
        for (id, row) in entries {
            let p = &row["program"];
            check(
                !programs.contains_key(id)
                    && hash(p) == row["digest"]
                    && p["schema"] == "h4.action/1"
                    && list(&p["held"])?.is_empty()
                    && p["ports"]["offer"]["action"] == "Reaction"
                    && p["ports"]["offer"].get("settlement_bonus").is_none()
                    && p["ports"]["offer"]["loadout"] == true,
            )?;
            programs.insert(id.clone(), p.clone());
        }
        self.0["immediate"] = json!({"attack":attack,"pin":hash(&data),"grants":entries});
        Ok(self)
    }

    pub(super) fn immediate(
        &self,
        life: &Life,
        policy: &Policy,
        s: &mut Session,
        mut x: Value,
    ) -> Result<Value> {
        let installed = &self.0["immediate"];
        let mut q = x["snapshot"].take();
        let id = key(&x["grant"])?;
        let p = &installed["grants"][id]["program"];
        let terms = &p["ports"]["offer"];
        let programs = &self.0["programs"];
        let who = key(&q["recipient"])?.to_owned();
        check(
            p.is_object()
                && q.get("response").is_none()
                && q.get("strike").is_none()
                && list(&q["sources"])?.is_empty()
                && x.get("extra").is_none(),
        )?;
        let run =
            |q: &Value| offer::execute((life, policy), key(&installed["pin"])?, id, p, q, programs);
        let ask = run(&q)?;
        s.context = hash(&json!([s.context, ask["context"]]));
        let accept: bool = unpack(&x["accept"])?;
        check(ask["status"] == "ask" && (!accept || ask["available"] == true))?;
        q["response"] =
            json!({"actor":who,"event":q["event"],"accept":accept,"context":ask["context"]});
        if !accept {
            return run(&q);
        }
        let attack = key(&installed["attack"])?;
        let slot = key(&x["slot"])?;
        let target = key(&x["target"])?;
        let b = &self.0["bindings"][key(&x["definition"])?];
        let actor = &q["actors"][&who];
        check(
            actor["attack_program"] == attack
                && b["program"] == attack
                && actor["equipment"]["choices"][slot]["item"] == b["weapon"]
                && b["weapon"].is_string(),
        )?;
        let mut hit = json!({"kind":"weapon","weapon":slot,"hands":x["hands"],"mode":x["mode"],"target":target});
        // Ask the actual strike evaluator which input shape is legal. This
        // preserves range, heavy, advantage and cancellation in one place.
        let probe = |h: &Value| {
            let mut trial = q.clone();
            trial["response"]["strike"] = h.clone();
            offer::probe((life, policy), terms, &trial, programs)
        };
        hit["faces"] = json!([1]);
        let n = if probe(&hit).is_ok() {
            1
        } else {
            hit["faces"] = json!([1, 1]);
            probe(&hit)?;
            2
        };
        let Some(faces) = s.ask(json!({"kind":"attack","pools":[{"dice":n,"sides":20}]}))? else {
            return s.pending();
        };
        hit["faces"] = faces;
        let result = probe(&hit)?;
        if result["landed"] == true {
            let mut pools = list(&result["requested"])?.to_vec();
            if x["optional"] == true {
                check(result["optional"].is_object())?;
                pools.push(result["optional"].clone());
            }
            let mut damage = json!({});
            if !pools.is_empty() {
                let Some(values) =
                    s.ask(json!({"kind":"damage","pools":pools,"critical":result["critical"]}))?
                else {
                    return s.pending();
                };
                let mut faces = list(&values)?.iter();
                for spec in pools {
                    damage[key(&spec["key"])?] = json!(faces
                        .by_ref()
                        .take(num(&spec["dice"])? as usize)
                        .collect::<Vec<_>>());
                }
                check(faces.next().is_none())?;
            }
            hit["damage"] = damage;
        }
        q["response"]["strike"] = hit;
        run(&q)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offer_is_bound_to_its_exact_attack_and_unheld_program() {
        let attack = json!({"ports":{"offer":{"action":"Attack"}}});
        let factory = || Factory(json!({"programs":{"a":attack}}));
        let p = json!({"schema":"h4.action/1","held":[],"ports":{"offer":{"action":"Reaction","loadout":true}}});
        let mut release =
            json!({"attack":hash(&attack),"grants":{"x":{"program":p,"digest":hash(&p)}}});
        assert!(factory().with_immediate(&release.to_string()).is_ok());
        let wrong =
            Factory(json!({"programs":{"a":{"ports":{"offer":{"action":"Attack","base":7}}}}}));
        assert!(wrong.with_immediate(&release.to_string()).is_err());
        release["grants"]["x"]["program"]["held"] = json!(["incomplete"]);
        assert!(factory().with_immediate(&release.to_string()).is_err());
        release["grants"]["x"]["digest"] = json!(hash(&release["grants"]["x"]["program"]));
        assert!(factory().with_immediate(&release.to_string()).is_err());
    }
}
