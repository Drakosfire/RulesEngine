//! Prices and recovery are immutable. The trusted host binds eligible sources,
//! actor and account owners, observed balances and occurrence identity.
use super::*;
mod composition;
pub mod ranked;

#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Account {
    capacity: u32,
    label: String,
    recover: MapOf<String, Value>,
}
#[derive(Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Choice {
    action: String,
    label: String,
    operation: String,
    pool: Option<String>,
    units: u32,
    turns: u32,
    sources: Vec<String>,
    effect: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Funding {
    accounts: MapOf<String, Account>,
    choices: MapOf<String, Choice>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    sources: Keys<String>,
    balances: MapOf<String, Option<u32>>,
    choice: Option<String>,
    occurrence: Option<String>,
    face: Option<u32>,
    hp: Option<u32>,
    maximum: Option<u32>,
    elapsed: Option<u32>,
    clear: Option<bool>,
}

/// Apply an admitted recovery amount. Only a complete refill can
/// establish a balance without a previous observation.
pub fn recovered_balance(capacity: u32, left: Option<u32>, amount: &Value) -> Option<u32> {
    if capacity == 0 || left.is_some_and(|n| n > capacity) {
        return None;
    }
    if amount == "full" {
        return Some(capacity);
    }
    let count = u32::try_from(amount.as_u64()?).ok()?;
    (1..=capacity)
        .contains(&count)
        .then_some(left?.saturating_add(count).min(capacity))
}

impl Funding {
    pub fn install(raw: &str) -> Result<Self> {
        let v: Value = serde_json::from_str(raw).map_err(|_| InvalidArtifact)?;
        let p = &v["program"];
        check(v["digest"] == hash(p))?;
        Self::parse(p)
    }
    fn parse(p: &Value) -> Result<Self> {
        check(
            p["schema"] == "h4.action/1"
                && p["proof"].as_str().is_some_and(|s| s.len() == 64)
                && list(&p["held"])?.is_empty()
                && p["ports"].as_object().is_some_and(|x| x.len() == 1),
        )?;
        let f: Self = unpack(&p["ports"]["funding"])?;
        check(!f.choices.is_empty())?;
        for (key, a) in &f.accounts {
            check(
                !key.is_empty()
                    && !a.label.is_empty()
                    && a.capacity > 0
                    && a.recover.iter().all(|(k, v)| {
                        !k.is_empty()
                            && (v == "full"
                                || v.as_u64().is_some_and(|n| n > 0 && n <= a.capacity as u64))
                    }),
            )?;
        }
        for (id, c) in &f.choices {
            check(
                !id.is_empty()
                    && !c.action.is_empty()
                    && !c.label.is_empty()
                    && !c.operation.is_empty()
                    && !c.sources.is_empty()
                    && c.sources.iter().all(|s| !s.is_empty())
                    && match &c.pool {
                        Some(k) => (1..=f.accounts.get(k).ok_or(InvalidArtifact)?.capacity)
                            .contains(&c.units),
                        None => c.units == 0 && (c.turns > 0 || c.effect["program"]["level"] == 0),
                    },
            )?;
            let e = &c.effect;
            check(match key(&e["kind"])? {
                "bundle" | "program" => composition::validate(e).is_ok(),
                "heal" => {
                    num(&e["sides"])? > 0
                        && num(&e["add"])? <= 100
                        && e.as_object().unwrap().len() == 3
                }
                "manual" => e
                    .as_object()
                    .unwrap()
                    .keys()
                    .all(|k| k == "kind" || (k == "forbid" && e[k].is_string())),
                "communication" => {
                    num(&e["rounds"])? > 0
                        && e["understanding"] == "species"
                        && e["route"]["medium"] == "speech"
                        && key(&e["route"]["category"]).is_ok()
                        && !list(&e["route"]["topics"])?.is_empty()
                        && num(&e["route"]["recall_hours"])? > 0
                        && e["route"]["influence"].is_boolean()
                }
                _ => false,
            })?;
        }
        Ok(f)
    }
    pub fn project(&self, input: Value) -> Result<Value> {
        if let Some(id) = input.get("choice").and_then(Value::as_str) {
            let c = self.choices.get(id).ok_or(InvalidRequest)?;
            check(!matches!(key(&c.effect["kind"])?, "program" | "bundle"))?;
        }
        self.quote(input)
    }
    fn quote(&self, input: Value) -> Result<Value> {
        let q: Request = unpack(&input)?;
        let mut offers = MapOf::new();
        let mut owned = Keys::new();
        for (id, c) in &self.choices {
            let witnesses: Vec<_> = c
                .sources
                .iter()
                .filter(|s| q.sources.contains(*s))
                .collect();
            if witnesses.is_empty() {
                continue;
            }
            let ready = if let Some(k) = &c.pool {
                let Some(balance) = q.balances.get(k) else {
                    continue;
                };
                owned.insert(k.clone());
                balance.is_some_and(|v| v >= c.units)
            } else {
                true
            };
            offers.insert(id.clone(), json!({"sources":witnesses,"ready":ready}));
        }
        let mut changes = MapOf::new();
        for (id, left) in &q.balances {
            let a = self.accounts.get(id).ok_or(InvalidRequest)?;
            check(owned.contains(id) && left.is_none_or(|n| n <= a.capacity))?;
            if let Some(amount) = q.occurrence.as_ref().and_then(|ev| a.recover.get(ev)) {
                let next = recovered_balance(a.capacity, *left, amount).ok_or(InvalidRequest)?;
                changes.insert(id.clone(), next);
            }
        }
        let mut gain = 0;
        if let Some(id) = q.choice {
            check(q.occurrence.is_none() && offers.get(&id).is_some_and(|v| v["ready"] == true))?;
            let c = &self.choices[&id];
            check(
                q.elapsed.unwrap_or_default() == c.turns
                    && q.clear.unwrap_or(false) == c.effect.get("forbid").is_some(),
            )?;
            if let Some(k) = &c.pool {
                changes.insert(k.clone(), q.balances[k].ok_or(InvalidRequest)? - c.units);
            }
            if c.effect["kind"] == "heal" {
                let roll = q.face.ok_or(InvalidRequest)?;
                let hp = q.hp.ok_or(InvalidRequest)?;
                let maximum = q.maximum.ok_or(InvalidRequest)?;
                check((1..=num(&c.effect["sides"])?).contains(&roll) && hp > 0 && hp <= maximum)?;
                gain = restored_hp(
                    hp,
                    maximum,
                    roll.checked_add(num(&c.effect["add"])?)
                        .ok_or(InvalidRequest)?,
                );
            } else {
                check(q.face.is_none())?;
            }
        } else {
            check(
                q.face.is_none()
                    && q.elapsed.is_none()
                    && q.clear.is_none()
                    && (q.occurrence.is_none() || !changes.is_empty()),
            )?;
        }
        Ok(json!({"offers":offers,"changes":changes,"gain":gain}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recover_only_admitted_units() {
        assert_eq!(recovered_balance(4, None, &json!("full")), Some(4));
        assert_eq!(recovered_balance(4, None, &json!(2)), None);
        assert_eq!(recovered_balance(4, Some(3), &json!(2)), Some(4));
        assert_eq!(recovered_balance(4, Some(5), &json!("full")), None);
        for invalid in [json!(0), json!(5), json!(-1), json!(true), json!("2")] {
            assert_eq!(recovered_balance(4, Some(0), &invalid), None);
        }
    }

    #[test]
    fn distinct_authorities_same_owner_and_occurrence() {
        let offer = |s: &str, n: u32| json!({"sources":[s],"action":"raise","label":"Raise","operation":"work","effect":{"kind":"manual"},"turns":0,"pool":"team","units":n});
        let p = json!({"schema":"h4.action/1","held":[],"proof":"a".repeat(64),"ports":{"funding":{
 "accounts":{"team":{"label":"Team","capacity":3,"recover":{"scene":1}}},
 "choices":{"first":offer("pilot",2),"second":offer("mate",1)}}}});
        let f = Funding::install(&json!({"program":p,"digest":hash(&p)}).to_string()).unwrap();
        let mut q = json!({"sources":["pilot"],"balances":{"team":3},"choice":"first"});
        let left = f.project(q.clone()).unwrap()["changes"]["team"].clone();
        assert_eq!(left, 1);
        q["balances"]["team"] = left;
        assert!(f.project(q.clone()).is_err());
        q["choice"] = json!("second");
        assert!(f.project(q.clone()).is_err());
        q["sources"] = json!(["mate"]);
        assert_eq!(f.project(q.clone()).unwrap()["changes"]["team"], 0);
        q["choice"] = Value::Null;
        q["occurrence"] = json!("turn");
        assert!(f.project(q.clone()).is_err());
        q["occurrence"] = json!("scene");
        for (before, after) in [(0, 1), (2, 3), (3, 3)] {
            q["balances"]["team"] = json!(before);
            assert_eq!(f.project(q.clone()).unwrap()["changes"]["team"], after);
        }
        q["balances"]["team"] = Value::Null;
        assert!(f.project(q).is_err());
    }
}
