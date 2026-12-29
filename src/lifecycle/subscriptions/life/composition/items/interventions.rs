//! A paid, optional change to the original roll. No second attack or reservation.
use super::*;

impl Factory {
    pub fn with_interventions(mut self, raw: &str) -> Result<Self> {
        let release: Value = serde_json::from_str(raw).map_err(|_| InvalidArtifact)?;
        let grants = release["grants"].as_object().ok_or(InvalidArtifact)?;
        check(!grants.is_empty())?;
        for g in grants.values() {
            let p = &g["program"];
            let i = &p["ports"]["intervention"];
            let pay = &i["payment"];
            check(
                key(&g["name"]).is_ok()
                    && p["schema"] == "h4.action/1"
                    && hash(p) == g["digest"]
                    && list(&p["held"])?.is_empty()
                    && key(&p["proof"])?.len() == 64
                    && p["ports"].as_object().is_some_and(|v| v.len() == 1)
                    && i["window"]
                        == json!({"test":"attack","result":"miss","owner":"self","optional":true})
                    && i.as_object().is_some_and(|v| v.len() == 4)
                    && i["limit"].as_object().is_some_and(|v| v.len() == 2)
                    && pay
                        .as_object()
                        .is_some_and(|v| v.len() == if i["add"] == "paid_die" { 4 } else { 2 })
                    && i["limit"]["per_attack"] == 1
                    && key(&i["limit"]["group"]).is_ok()
                    && pay["units"] == 1
                    && key(&pay["key"]).is_ok(),
            )?;
            if i["add"] == "paid_die" {
                check(
                    (2..=100).contains(&num(&pay["sides"])?)
                        && (2..=100).contains(&num(&pay["capacity"])?),
                )?;
            } else {
                check(
                    (1..=100).contains(&num(&i["add"])?)
                        && pay.get("capacity").is_none()
                        && pay.get("sides").is_none(),
                )?;
            }
        }
        self.0["interventions"] = release;
        Ok(self)
    }

    pub(super) fn adjust(
        &self,
        s: &mut Session,
        x: &Value,
        q: &Value,
        t: &mut Value,
        initial: &Value,
    ) -> Result<Option<Value>> {
        let Some(fact) = x.get("intervention") else {
            return Ok(None);
        };
        let g = &self.0["interventions"]["grants"][key(&fact["grant"])?];
        let i = &g["program"]["ports"]["intervention"];
        let pay = &i["payment"];
        check(
            i.is_object()
                && fact["actor"] == q["owner"]
                && fact["pool"] == pay["key"]
                && fact["used"] == false
                && fact.get("remaining").is_some(),
        )?;
        let before = &fact["remaining"];
        let variable = i["add"] == "paid_die";
        if !before.is_null() {
            let n = num(before)?;
            check(!variable || n <= num(&pay["capacity"])?)?;
            if n == 0 {
                return Ok(None);
            }
        } else {
            check(variable)?
        }
        let roll = &initial["roll"];
        if initial["landed"] == true
            || list(&t["natural"])?
                .iter()
                .any(|v| v["natural_roll"] == roll["face"])
        {
            return Ok(None);
        }
        let total = roll["total"].as_i64().ok_or(InvalidRequest)?;
        let ac = num(&q["actors"][key(&x["target"])?]["ac"])?;
        let gap = i64::from(ac).checked_sub(total).ok_or(InvalidRequest)?;
        let max = if variable {
            num(&pay["sides"])?
        } else {
            num(&i["add"])?
        };
        if !(1..=i64::from(max)).contains(&gap) {
            return Ok(None);
        }
        let question = json!({"kind":"intervention","grant":fact["grant"],"name":g["name"],"proof":g["digest"],
          "remaining":before,"capacity":pay["capacity"],"sides":pay["sides"],"total":total,"ac":ac,"needed":gap,"maximum":max});
        let Some(v) = s.ask(question)? else {
            return Ok(None);
        };
        // [0] passes. [1, opening?, face?] spends exactly one unit, even on failure.
        if v == json!([0]) {
            return Ok(None);
        }
        let mut parts = list(&v)?.iter();
        check(parts.next() == Some(&json!(1)))?;
        let start = if before.is_null() {
            let n = num(parts.next().ok_or(InvalidRequest)?)?;
            check((1..=num(&pay["capacity"])?).contains(&n))?;
            n
        } else {
            num(before)?
        };
        let amount = if variable {
            num(parts.next().ok_or(InvalidRequest)?)?
        } else {
            max
        };
        check(parts.next().is_none() && (1..=max).contains(&amount))?;
        t["settlement_bonus"] = json!(amount);
        Ok(Some(
            json!({"grant":fact["grant"],"name":g["name"],"pool":pay["key"],"before":start,"remaining":start-1,
           "original":total,"amount":amount,"total":total+i64::from(amount),"ac":ac,"proof":g["digest"]}),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_installed_self_owned_unheld_programs() {
        let g = json!({"window":{"test":"attack","result":"miss","owner":"self","optional":true},
            "limit":{"group":"test","per_attack":1},"payment":{"key":"pool","units":1},"add":4});
        let mut p = json!({"schema":"h4.action/1","ports":{"intervention":g},"proof":"f".repeat(64),"held":[]});
        let load = |p: &Value, pin: String| {
            Factory(json!({})).with_interventions(
                &json!({"grants":{"x":{"name":"generic","digest":pin,"program":p}}}).to_string(),
            )
        };
        assert!(load(&p, hash(&p)).is_ok());
        for k in ["limit", "payment"] {
            let mut bad = p.clone();
            bad["ports"]["intervention"][k]["other"] = json!(true);
            assert!(load(&bad, hash(&bad)).is_err());
        }
        let mut base = json!({"bindings":{"test":{"program":"a"}},"programs":{"a":{"schema":"h4.action/1","held":[],"ports":{"item":{}}}},"proof":{"a":"f".repeat(64)}});
        assert!(Factory::admit(&base.to_string()).is_ok());
        let mut embedded = base.clone();
        embedded["immediate"] = json!({});
        assert!(Factory::admit(&embedded.to_string()).is_err());
        base["interventions"] = json!({});
        assert!(Factory::admit(&base.to_string()).is_err());
        base.as_object_mut().unwrap().remove("interventions");
        base["programs"]["a"]["ports"]["offer"] = json!({"settlement_bonus":3});
        assert!(Factory::admit(&base.to_string()).is_err());
        assert!(load(&p, "a".repeat(64)).is_err());
        p["held"] = json!(["payment"]);
        assert!(load(&p, hash(&p)).is_err());
        p["held"] = json!([]);
        p["ports"]["intervention"]["window"]["owner"] = json!("other");
        assert!(load(&p, hash(&p)).is_err());
    }
}
