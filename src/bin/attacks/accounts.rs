//! Bind each independent resource to its own rank. This projection
//! cannot select an action, authorize a debit or supply a starting balance.
use super::{json, BTreeMap, BTreeSet, Deserialize, Digest, Progression, Sha256, Value};
use rulesengine::lifecycle::subscriptions::life::composition::economy::funding;

pub(super) const PIN: &str = "88c327a5fb16dea87e4699f1bf57e874385bf8ddeedc6c0c3b7cacdb6a76cb83";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Account {
    resource: String,
    recover: BTreeMap<String, Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Accounts {
    progression: String,
    independent: BTreeMap<String, Account>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Observation {
    occurrence: Option<String>,
}

impl Accounts {
    pub(super) fn project(&self, capacities: Value, input: &Observation) -> Option<Value> {
        if input
            .occurrence
            .as_ref()
            .is_some_and(|e| e.trim().is_empty())
        {
            return None;
        }
        let mut rows = BTreeMap::new();
        for (owner, pair) in capacities["independent"].as_object()? {
            let [tier, capacity]: [u32; 2] = serde_json::from_value(pair.clone()).ok()?;
            let rule = self.independent.get(owner)?;
            let restored = match input.occurrence.as_ref().and_then(|e| rule.recover.get(e)) {
                Some(amount) => Some(funding::recovered_balance(capacity, None, amount)?),
                None => None,
            };
            rows.insert(
                owner,
                json!({"tier":tier,"capacity":capacity,"resource":rule.resource,
                "recover":rule.recover,"restored":restored}),
            );
        }
        Some(json!(rows))
    }
}

impl Progression {
    pub fn attach_accounts(&mut self, raw: &str, rank_digest: &str) -> Option<()> {
        if self.accounts.is_some() || format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN {
            return None;
        }
        let mut body: Value = serde_json::from_str(raw).ok()?;
        if body["schema"] != "h4.action/1"
            || body["held"] != json!([])
            || body["ports"].as_object()?.len() != 1
        {
            return None;
        }
        self.install_accounts(
            serde_json::from_value(body["ports"]["ranked_accounts"].take()).ok()?,
            rank_digest,
        )
    }

    pub(super) fn install_accounts(&mut self, terms: Accounts, rank_digest: &str) -> Option<()> {
        let pools = self.pools.as_ref()?;
        let mut seen = BTreeSet::new();
        if terms.progression != rank_digest
            || terms.independent.is_empty()
            || !terms.independent.keys().eq(pools.independent_owners())
            || terms.independent.values().any(|a| {
                a.resource.trim().is_empty()
                    || !seen.insert(a.resource.clone())
                    || a.recover.is_empty()
                    || a.recover
                        .iter()
                        .any(|(key, value)| key.trim().is_empty() || value != "full")
            })
        {
            return None;
        }
        self.accounts = Some(terms);
        Some(())
    }
}
