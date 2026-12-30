//! Specialize quantities before the ordinary funding path evaluates a request.
//! The worker supplies validated progression answers, never client amounts.
use super::*;

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Basis {
    Limit,
    Bonus,
}
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Benefit {
    RankAdd,
    BonusTemporary,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    source: String,
    basis: Basis,
    benefit: Option<Benefit>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Quantities {
    progression: String,
    bindings: MapOf<String, Binding>,
}

pub struct Schedule {
    base: Funding,
    terms: Option<Quantities>,
}

impl Schedule {
    pub fn install(raw: &str, progression: Option<&str>) -> Result<Self> {
        let mut v: Value = serde_json::from_str(raw).map_err(|_| InvalidArtifact)?;
        check(v["digest"] == hash(&v["program"]))?;
        let Some(data) = v["program"]["ports"]["funding"]
            .as_object_mut()
            .ok_or(InvalidArtifact)?
            .remove("quantities")
        else {
            return Ok(Self {
                base: Funding::parse(&v["program"])?,
                terms: None,
            });
        };
        let terms: Quantities = unpack(&data)?;
        check(
            !terms.bindings.is_empty()
                && terms.progression.len() == 64
                && Some(terms.progression.as_str()) == progression,
        )?;
        let base = Funding::parse(&v["program"])?;
        let mut seen = Keys::new();
        for (pool, term) in &terms.bindings {
            let mut routes = base
                .choices
                .values()
                .filter(|c| c.pool.as_ref() == Some(pool));
            let c = routes.next().ok_or(InvalidArtifact)?;
            check(
                routes.next().is_none()
                    && c.sources == [term.source.clone()]
                    && seen.insert(&term.source),
            )?;
            let e = &c.effect;
            check(match term.benefit {
                Some(Benefit::RankAdd) => {
                    term.basis == Basis::Limit && e["kind"] == "heal" && e["add"] == 1
                }
                Some(Benefit::BonusTemporary) => {
                    term.basis == Basis::Bonus
                        && e["kind"] == "bundle"
                        && list(&e["effects"])?.iter().any(|x| {
                            x["kind"] == "temporary" && x["amount"] == base.accounts[pool].capacity
                        })
                }
                None => e["kind"] != "heal" && e["kind"] != "bundle",
            })?;
        }
        Ok(Self {
            base,
            terms: Some(terms),
        })
    }

    /// The supplied resolver belongs to the installed progression program. Keep
    /// the legacy envelope intact and never bill a saved continuation twice.
    pub fn run(
        &self,
        mut input: Value,
        resolve: impl FnOnce(Value) -> Option<Value>,
        use_terms: impl FnOnce(&Funding, Value) -> Result<Value>,
    ) -> Result<Value> {
        let Some(terms) = &self.terms else {
            return use_terms(&self.base, input);
        };
        if !input["facts"]["event"].is_null()
            && input
                .as_object()
                .is_some_and(|v| v.len() == 2 && v.contains_key("choice"))
        {
            return use_terms(&self.base, input);
        }
        let context = input
            .as_object_mut()
            .and_then(|v| v.remove("rank_context"))
            .ok_or(InvalidRequest)?;
        let derived = resolve(context).ok_or(InvalidRequest)?;
        let sources: Keys<String> = unpack(&input["sources"])?;
        let (bound, values) = self.bind(terms, &derived, &sources)?;
        let mut answer = use_terms(&bound, input)?;
        if answer.get("offers").is_some() {
            answer["quantities"] = values;
        }
        Ok(answer)
    }

    fn bind(
        &self,
        terms: &Quantities,
        derived: &Value,
        sources: &Keys<String>,
    ) -> Result<(Funding, Value)> {
        let first = num(&derived["total"])? == 1;
        let mut accounts = MapOf::new();
        let mut choices = MapOf::new();
        let mut values = json!({});
        let mut matched = Keys::new();
        for (id, route) in &self.base.choices {
            if !route.sources.iter().any(|s| sources.contains(s)) {
                continue;
            }
            let term = route.pool.as_ref().and_then(|k| terms.bindings.get(k));
            // A scaled grant is no evidence for a slot or a separate alternative.
            if !first && term.is_none() {
                continue;
            }
            let mut choice = route.clone();
            if let Some(k) = &route.pool {
                let mut account = self.base.accounts[k].clone();
                if let Some(link) = term {
                    let limit = &derived["limits"][k];
                    let capacity = match link.basis {
                        Basis::Bonus => num(&derived["bonus"])?,
                        Basis::Limit => num(&limit["capacity"])?,
                    };
                    check(
                        capacity > 0
                            && capacity >= route.units
                            && (!first || capacity == account.capacity),
                    )?;
                    account.capacity = capacity;
                    let amount = match link.benefit {
                        Some(Benefit::RankAdd) => {
                            let n = num(&limit["rank"])?;
                            check(n > 0)?;
                            choice.effect["add"] = json!(n);
                            Some(n)
                        }
                        Some(Benefit::BonusTemporary) => {
                            let items = choice.effect["effects"]
                                .as_array_mut()
                                .ok_or(InvalidArtifact)?;
                            let step = items
                                .iter_mut()
                                .find(|s| s["kind"] == "temporary")
                                .ok_or(InvalidArtifact)?;
                            step["amount"] = json!(capacity);
                            Some(capacity)
                        }
                        None => None,
                    };
                    values[k] = json!({"capacity":capacity,"amount":amount});
                }
                accounts.insert(k.clone(), account);
            }
            matched.extend(
                route
                    .sources
                    .iter()
                    .filter(|s| sources.contains(*s))
                    .cloned(),
            );
            choices.insert(id.clone(), choice);
        }
        check(!sources.is_empty() && matched == *sources)?;
        Ok((Funding { accounts, choices }, values))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn program() -> Value {
        let row = json!({"action":"restore","label":"Restore","operation":"work","sources":["medic"],"pool":"aid","units":1,"turns":0,"effect":{"kind":"heal","sides":6,"add":1}});
        json!({"schema":"h4.action/1","proof":"c".repeat(64),"held":[],"ports":{"funding":{
            "accounts":{"aid":{"capacity":2,"label":"Stock","recover":{"scene":1,"day":"full"}}},
            "choices":{"treat":row},
            "quantities":{"progression":"b".repeat(64),"bindings":{"aid":{"source":"medic","basis":"limit","benefit":"rank_add"}}}
        }}})
    }
    fn install(p: Value) -> Result<Schedule> {
        Schedule::install(
            &json!({"digest":hash(&p),"program":p}).to_string(),
            Some(&"b".repeat(64)),
        )
    }
    #[test]
    fn mismatched_program_or_source_cannot_pair() {
        let mut p = program();
        assert!(
            Schedule::install(&json!({"digest":hash(&p),"program":p}).to_string(), None).is_err()
        );
        for (k, x) in [
            ("source", "other"),
            ("basis", "bonus"),
            ("benefit", "bonus_temporary"),
        ] {
            p = program();
            p["ports"]["funding"]["quantities"]["bindings"]["aid"][k] = json!(x);
            assert!(install(p.clone()).is_err());
        }
    }
    #[test]
    fn reuse_spending_and_recovery_with_separate_operands() {
        let f = install(program()).unwrap();
        let quote = |q| {
            f.run(
                q,
                |_| Some(json!({"total":10,"limits":{"aid":{"rank":5,"capacity":3}}})),
                Funding::project,
            )
        };
        let mut q = json!({"sources":["medic"],"balances":{"aid":1},"choice":"treat","face":3,"hp":5,"maximum":40});
        assert!(quote(q.clone()).is_err());
        q["rank_context"] = json!({});
        let r = quote(q.clone()).unwrap();
        assert_eq!(r["changes"]["aid"], 0);
        assert_eq!(r["gain"], 8);
        q["balances"]["aid"] = json!(0);
        assert!(quote(q.clone()).is_err());
        let mut rest = json!({"sources":["medic"],"rank_context":{},"balances":{"aid":2},"occurrence":"scene"});
        assert_eq!(quote(rest.clone()).unwrap()["changes"]["aid"], 3);
        rest["balances"]["aid"] = Value::Null;
        assert!(quote(rest.clone()).is_err());
        rest["occurrence"] = json!("day");
        assert_eq!(quote(rest.clone()).unwrap()["changes"]["aid"], 3);
        rest["balances"]["aid"] = json!(4);
        assert!(quote(rest).is_err());
    }
}
