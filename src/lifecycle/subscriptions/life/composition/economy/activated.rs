//! Install self activations into the same receipt policy as ordinary actions.
use super::*;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Payment {
    key: String,
    pool: String,
    feature: String,
    sides: u32,
    capacity: u32,
    units: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Port {
    budget: String,
    payment: Option<Payment>,
    effects: Vec<Effect>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Effect {
    kind: String,
    until: String,
    value: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    grant: String,
    face: Option<u32>,
    ended: bool,
    restarted: bool,
}
pub struct Grants(MapOf<String, (String, Port)>);
impl Grants {
    pub fn install(raw: &str, policy: &mut Policy) -> Result<Self> {
        let v: Value = serde_json::from_str(raw).map_err(|_| InvalidArtifact)?;
        let mut grants = MapOf::new();
        for (id, entry) in v["grants"].as_object().ok_or(InvalidArtifact)? {
            let p = &entry["program"];
            let pin = hash(p);
            check(
                !id.is_empty()
                    && !policy.operations.contains_key(id)
                    && entry["digest"] == pin
                    && p["schema"] == "h4.action/1"
                    && p["proof"].as_str().is_some_and(|s| s.len() == 64)
                    && list(&p["held"])?.is_empty()
                    && p["ports"].as_object().is_some_and(|o| o.len() == 1),
            )?;
            let port: Port = unpack(&p["ports"]["activate"])?;
            let budget = policy.pools.get(&port.budget).ok_or(InvalidArtifact)?;
            check(budget.window == "own" && !port.effects.is_empty())?;
            let mut seen = Keys::new();
            for e in &port.effects {
                check(
                    seen.insert(e.kind.clone())
                        && matches!(e.until.as_str(), "turn_end" | "next_start")
                        && match e.kind.as_str() {
                            "armor" => {
                                e.value.as_deref() == Some("paid_die") && port.payment.is_some()
                            }
                            "nonprovoking" => e.value.is_none(),
                            _ => false,
                        },
                )?;
            }
            let mut op: Op =
                unpack(&json!({"own":true,"pools":[port.budget],"units":1,"requires":id}))?;
            if let Some(pay) = &port.payment {
                let pool = policy.pools.get(&pay.pool).ok_or(InvalidArtifact)?;
                check(
                    pay.pool != port.budget
                        && pool.requires.as_ref() == Some(&pay.feature)
                        && !pay.feature.is_empty()
                        && pay.units == 1
                        && pay.capacity == pool.units
                        && (2..=100).contains(&pay.sides)
                        && pool.label.to_lowercase() == pay.key
                        && seen.contains("armor"),
                )?;
                op.costs.insert(pay.pool.clone(), pay.units);
            }
            policy.operations.insert(id.clone(), op);
            grants.insert(id.clone(), (pin, port));
        }
        check(!grants.is_empty())?;
        Ok(Self(grants))
    }
    // Pure projection. The host commits the policy quote once and replays
    // this part with the original face and observed boundaries only.
    pub fn project(&self, input: Value) -> Result<Value> {
        let q: Query = unpack(&input)?;
        let (pin, port) = self.0.get(&q.grant).ok_or(InvalidRequest)?;
        check(!q.restarted || q.ended)?;
        check(match (&port.payment, q.face) {
            (None, None) => true,
            (Some(p), Some(v)) => (1..=p.sides).contains(&v),
            _ => false,
        })?;
        let effects: Vec<_> = port
            .effects
            .iter()
            .filter(|e| {
                if e.until == "turn_end" {
                    !q.ended
                } else {
                    !q.restarted
                }
            })
            .map(|e| json!({"kind":e.kind,"until":e.until,"value":e.value.as_ref().and(q.face)}))
            .collect();
        Ok(json!({"status":"projected","proof":pin,"effects":effects}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alternative_budget_resource_and_clocks() {
        let mut policy:Policy=unpack(&json!({"pools":{"minor":{"units":2,"label":"Minor","window":"own"},"spark":{"units":3,"label":"Energy","window":"rest","requires":"talent"}},"operations":{},"modifiers":{}})).unwrap();
        let mut p = json!({"schema":"h4.action/1","held":[],"proof":"a".repeat(64),"ports":{"activate":{"budget":"minor","payment":{"feature":"talent","pool":"spark","key":"energy","units":1,"sides":6,"capacity":3},"effects":[{"kind":"armor","until":"turn_end","value":"paid_die"},{"kind":"nonprovoking","until":"next_start"}]}}});
        let raw =
            |p: &Value| json!({"grants":{"different":{"digest":hash(p),"program":p}}}).to_string();
        let mut bad: Policy = unpack(&json!({"pools":{},"operations":{},"modifiers":{}})).unwrap();
        assert!(Grants::install(&raw(&p), &mut bad).is_err());
        let installed = Grants::install(&raw(&p), &mut policy).unwrap();
        let query = |face, ended, restarted| {
            installed.project(
                json!({"grant":"different","face":face,"ended":ended,"restarted":restarted}),
            )
        };
        assert!(query(7, false, false).is_err());
        assert!(query(6, false, true).is_err());
        assert_eq!(query(6, false, false).unwrap()["effects"][0]["value"], 6);
        assert_eq!(
            query(6, true, false).unwrap()["effects"],
            json!([{"kind":"nonprovoking","until":"next_start","value":null}])
        );
        assert_eq!(query(6, true, true).unwrap()["effects"], json!([]));
        let mut q = json!({"actor":"a","owner":"a","event":"e","windows":{"own":"t","rest":"r"},"features":["talent","different"],"receipts":[]});
        q["receipts"] =
            policy.project(q.clone()).unwrap()["choices"]["different"][0]["receipts"].clone();
        q["event"] = json!("f");
        let after = policy.project(q).unwrap();
        assert_eq!(after["balances"]["minor"]["left"], 1);
        assert_eq!(after["balances"]["spark"]["left"], 2);
        p["ports"]["activate"]["effects"][0]["until"] = json!("arbitrary");
        policy.operations.clear();
        assert!(Grants::install(&raw(&p), &mut policy).is_err());
    }
}
