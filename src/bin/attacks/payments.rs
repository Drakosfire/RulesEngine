//! Eligible funding schedules for an already qualified source.
//! The host supplies supported tiers, never the exchange policy or a balance.
use super::{accounts, json, BTreeMap, BTreeSet, Deserialize, Digest, Progression, Sha256, Value};

const PIN: &str = "ed975c0b583794e55305ad3d894254fb3134d550ab9aea92333555b61e681e3c";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Group {
    owners: Vec<String>,
    independent: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    source: String,
    payer: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Payments {
    accounts: String,
    groups: BTreeMap<String, Group>,
    routes: Vec<Route>,
}

impl Progression {
    pub fn attach_payments(&mut self, raw: &str) -> Option<()> {
        if self.payments.is_some()
            || self.accounts.is_none()
            || format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN
        {
            return None;
        }
        let mut body: Value = serde_json::from_str(raw).ok()?;
        if body["schema"] != "h4.action/1"
            || body["held"] != json!([])
            || body["ports"].as_object()?.len() != 1
        {
            return None;
        }
        let terms: Payments =
            serde_json::from_value(body["ports"]["ranked_payments"].take()).ok()?;
        let pools = self.pools.as_ref()?;
        let unique = terms.validate()?;
        let independent: BTreeSet<_> = pools.independent_owners().collect();
        if terms.accounts != accounts::PIN
            || !pools.covers(unique.into_iter())
            || terms.groups.values().any(|g| {
                g.owners
                    .iter()
                    .any(|k| independent.contains(k) != g.independent)
            })
        {
            return None;
        }
        self.payments = Some(terms);
        Some(())
    }
}

impl Payments {
    fn validate(&self) -> Option<BTreeSet<&String>> {
        let mut owners = BTreeSet::new();
        let mut pairs = BTreeSet::new();
        if self.routes.is_empty() || self.groups.values().filter(|g| !g.independent).count() != 1 {
            return None;
        }
        for (k, g) in &self.groups {
            if k.trim().is_empty()
                || g.owners.is_empty()
                || (g.independent && g.owners.len() != 1)
                || !g.owners.iter().all(|owner| owners.insert(owner))
            {
                return None;
            }
        }
        for r in &self.routes {
            if r.payer == r.source
                || !self.groups.contains_key(&r.payer)
                || !self.groups.contains_key(&r.source)
                || !pairs.insert((&r.source, &r.payer))
            {
                return None;
            }
        }
        Some(owners)
    }

    pub(super) fn project(&self, mut qualified: Value, tiers: &[u32]) -> Option<Value> {
        if qualified["status"] == "hold" {
            return Some(qualified);
        }
        let source = qualified["source"].as_str()?;
        let minimum = qualified["tier"].as_u64()?;
        if qualified["status"] != "qualified"
            || (minimum == 0) != tiers.is_empty()
            || tiers.contains(&0)
            || tiers.windows(2).any(|p| p[0] >= p[1])
        {
            return None;
        }
        let (origin, _) = self
            .groups
            .iter()
            .find(|(_, group)| group.owners.iter().any(|x| x == source))?;
        let mut options = Vec::new();
        let pools = &qualified["pools"];
        for (key, group) in &self.groups {
            if origin != key
                && !self
                    .routes
                    .iter()
                    .any(|r| r.source == *origin && r.payer == *key)
            {
                continue;
            }
            if group.independent {
                let owner = group.owners.first()?;
                let Some(pair) = pools["independent"].as_object()?.get(owner) else {
                    continue;
                };
                let [tier, capacity]: [u32; 2] = serde_json::from_value(pair.clone()).ok()?;
                if u64::from(tier) >= minimum && tiers.contains(&tier) {
                    options.push(json!({"owner":owner,"tier":tier,"capacity":capacity}));
                }
            } else if let Some(counts) = pools["shared"]["counts"].as_array() {
                for &tier in tiers {
                    if u64::from(tier) < minimum {
                        continue;
                    }
                    if let Some(capacity) = counts
                        .get(tier as usize - 1)
                        .and_then(Value::as_u64)
                        .filter(|n| *n > 0)
                    {
                        options.push(json!({"owner":null,"tier":tier,"capacity":capacity}));
                    }
                }
            }
        }
        if minimum > 0 && options.is_empty() {
            return Some(
                json!({"status":"hold","reason":if pools["shared"]["held"]==true {"schedule"} else {"payment"}}),
            );
        }
        qualified["payments"] = json!(options);
        Some(qualified)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn terms() -> Payments {
        serde_json::from_value(json!({"accounts":"prior","groups":{
            "crew":{"owners":["scout","pilot"],"independent":false},
            "cell":{"owners":["engineer"],"independent":true}},
            "routes":[{"source":"cell","payer":"crew"}]}))
        .unwrap()
    }
    fn observed(source: &str) -> Value {
        json!({"status":"qualified","source":source,"tier":2,
        "pools":{"shared":{"counts":[3,1,2]},"independent":{"engineer":[2,4]}}})
    }
    #[test]
    fn directional_and_distinct() {
        let p = terms();
        assert_eq!(p.validate().unwrap().len(), 3);
        let result = p.project(observed("engineer"), &[1, 2]).unwrap();
        assert_eq!(
            result["payments"],
            json!([{"owner":"engineer","tier":2,"capacity":4},{"owner":null,"tier":2,"capacity":1}])
        );
        assert_eq!(
            p.project(observed("scout"), &[1, 2, 3]).unwrap()["payments"],
            json!([{"owner":null,"tier":2,"capacity":1},{"owner":null,"tier":3,"capacity":2}])
        );
        assert_eq!(
            p.project(observed("scout"), &[1]).unwrap()["reason"],
            "payment"
        );
    }
    #[test]
    fn ambiguous_or_unavailable() {
        let mut p = terms();
        let mut q = observed("scout");
        q["pools"]["shared"] = json!({"held":true});
        assert_eq!(p.project(q, &[2]).unwrap()["reason"], "schedule");
        assert!(p.project(observed("pilot"), &[2, 2]).is_none());
        assert!(p.project(observed("pilot"), &[0, 1]).is_none());
        assert!(p.project(observed("pilot"), &[]).is_none());
        assert!(p.project(observed("unknown"), &[1]).is_none());
        p.groups
            .get_mut("crew")
            .unwrap()
            .owners
            .push("engineer".into());
        assert!(p.validate().is_none());
    }
}
