//! A pure projection. The trusted host supplies a participant's current
//! clocks and prior receipts. Only the installed program supplies terms.
use super::*;
use serde::Deserialize;
use std::collections::{BTreeMap as MapOf, BTreeSet as Keys};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pool {
    label: String,
    window: String,
    units: u32,
    #[serde(default)]
    requires: Option<String>,
    #[serde(default)]
    only: Vec<String>,
    #[serde(default)]
    except: Vec<String>,
    #[serde(default)]
    cap: Option<u32>,
    #[serde(default)]
    refresh: MapOf<String, String>,
    #[serde(default)]
    costs: MapOf<String, u32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Op {
    pools: Vec<String>,
    units: u32,
    own: bool,
    #[serde(default)]
    trigger: bool,
    #[serde(default)]
    measured: bool,
    #[serde(default)]
    requires: Option<String>,
    #[serde(default)]
    costs: MapOf<String, u32>,
    #[serde(default)]
    children: Option<u32>,
    #[serde(default)]
    tiers: MapOf<String, u32>,
    #[serde(default)]
    replaces: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Mod {
    #[serde(default)]
    deny: Vec<String>,
    #[serde(default)]
    exclusive: Vec<String>,
    #[serde(default)]
    cap: Option<u32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    pools: MapOf<String, Pool>,
    operations: MapOf<String, Op>,
    modifiers: MapOf<String, Mod>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    actor: String,
    owner: String,
    event: String,
    windows: MapOf<String, String>,
    features: Keys<String>,
    receipts: Vec<Receipt>,
    #[serde(default)]
    trigger: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    resource: Option<String>,
    #[serde(default)]
    units: Option<u32>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    actor: String,
    event: String,
    pool: String,
    window: String,
    units: u32,
    #[serde(default)]
    parent: Option<String>,
    #[serde(default)]
    sequence: u32,
    #[serde(default)]
    capacity: u32,
    #[serde(default)]
    operation: String,
    #[serde(default)]
    resource: Option<String>,
}

// The older offer ABI supplies a trusted class and level instead of
// feature keys. Keep its maximum and the ordinary attack in agreement.
pub(super) fn limit(terms: &Value, actor: &Value) -> Result<u32> {
    let level = num(&actor["class_level"])?;
    let mut capacity = num(&terms["base"])?;
    for tier in list(&terms["tiers"])? {
        if actor["class"] == tier["class"] && level >= num(&tier["level"])? {
            capacity = capacity.max(num(&tier["count"])?);
        }
    }
    Ok(capacity)
}

pub(super) fn advance(attack: &mut Value, q: &Value, maximum: u32) -> Result<()> {
    let used = num(&attack["used"])?;
    let capacity = num(&attack["limit"])?;
    check(
        attack["kind"] == "Attack"
            && attack["active"] == true
            && attack["id"] == q["parent"]
            && key(&q["parent"]).is_ok()
            && used < capacity
            && capacity <= maximum
            && q["index"] == used,
    )?;
    attack["used"] = json!(used + 1);
    Ok(())
}

impl Policy {
    pub fn admit(raw: &str) -> Result<Self> {
        let p: Value = serde_json::from_str(raw).map_err(|_| InvalidArtifact)?;
        let port = &p["ports"]["economy"];
        check(
            p["schema"] == "h4.action/1"
                && list(&p["held"])?.is_empty()
                && p["proof"] == hash(port),
        )?;
        let policy: Self = unpack(port)?;
        let pools = &policy.pools;
        check(!pools.is_empty() && !policy.operations.is_empty())?;
        let valid =
            |cost: &MapOf<String, u32>| cost.iter().all(|(k, n)| pools.contains_key(k) && *n > 0);
        for (id, x) in pools {
            check(
                !id.is_empty()
                    && !x.label.is_empty()
                    && !x.window.is_empty()
                    && x.units > 0
                    && x.cap != Some(0)
                    && valid(&x.costs)
                    && !x.costs.contains_key(id)
                    && x.only
                        .iter()
                        .chain(&x.except)
                        .all(|k| policy.operations.contains_key(k)),
            )?;
        }
        for (k, x) in &policy.operations {
            check(
                !k.is_empty()
                    && x.units > 0
                    && valid(&x.costs)
                    && x.children != Some(0)
                    && x.tiers.values().all(|n| *n > 0)
                    && (!x.pools.is_empty() || x.replaces.is_some())
                    && x.pools
                        .iter()
                        .all(|v| pools.contains_key(v) && !x.costs.contains_key(v))
                    && x.replaces.as_ref().map_or(true, |v| {
                        policy
                            .operations
                            .get(v)
                            .is_some_and(|o| o.children.is_some())
                    }),
            )?;
        }
        for m in policy.modifiers.values() {
            check(
                m.cap != Some(0)
                    && m.deny
                        .iter()
                        .chain(&m.exclusive)
                        .all(|k| pools.contains_key(k)),
            )?;
        }
        Ok(policy)
    }
    pub fn project(&self, input: Value) -> Result<Value> {
        let q: Query = unpack(&input)?;
        check(
            !q.actor.is_empty()
                && !q.owner.is_empty()
                && !q.event.is_empty()
                && q.units != Some(0)
                && q.receipts.iter().all(|r| {
                    r.actor == q.actor && r.event != q.event && self.pools.contains_key(&r.pool)
                }),
        )?;
        let mut balances = MapOf::new();
        let mut current = MapOf::new();
        for (name, p) in &self.pools {
            let mut overrides = p.refresh.iter().filter(|(f, _)| q.features.contains(*f));
            let clock = overrides.next().map_or(&p.window, |(_, v)| v);
            check(overrides.next().is_none())?;
            let window = q
                .windows
                .get(clock)
                .filter(|s| !s.is_empty())
                .ok_or(InvalidRequest)?;
            let active: Vec<_> = q
                .receipts
                .iter()
                .filter(|r| &r.pool == name && &r.window == window)
                .collect();
            let spent = active
                .iter()
                .try_fold(0u32, |total, r| total.checked_add(r.units))
                .ok_or(InvalidRequest)?;
            let enabled = p.requires.as_ref().map_or(true, |v| q.features.contains(v));
            balances.insert(name,json!({"label":p.label,"capacity":p.units,"window":window,"enabled":enabled,"left":p.units.saturating_sub(spent)}));
            current.insert(name, active);
        }
        let mods: Vec<_> = q
            .features
            .iter()
            .filter_map(|k| self.modifiers.get(k))
            .collect();
        let allowed = |id: &String| {
            balances[id]["enabled"] == true
                && !mods.iter().any(|m| {
                    m.deny.contains(id)
                        || (m.exclusive.contains(id)
                            && m.exclusive
                                .iter()
                                .any(|k| k != id && !current[k].is_empty()))
                })
        };
        let mut choices = MapOf::new();
        for (id, op) in &self.operations {
            let mut choices_for_op = vec![];
            choices.insert(id, Vec::new());
            if op
                .requires
                .as_ref()
                .is_some_and(|k| !q.features.contains(k))
                || op.own && q.owner != q.actor
                || op.trigger && q.trigger.as_deref().unwrap_or("").is_empty()
            {
                continue;
            }
            let base = op.replaces.as_ref().unwrap_or(id);
            let root = &self.operations[base];
            for source in &root.pools {
                let p = &self.pools[source];
                if !allowed(source)
                    || q.source.as_ref().is_some_and(|v| v != source)
                    || !p.only.is_empty() && !p.only.contains(base)
                    || p.except.contains(base)
                {
                    continue;
                }
                let cap = mods
                    .iter()
                    .filter_map(|m| m.cap)
                    .chain(p.cap)
                    .min()
                    .unwrap_or(u32::MAX);
                let mut capacity = root.children.map_or(0, |v| {
                    root.tiers
                        .iter()
                        .filter(|(f, _)| q.features.contains(*f))
                        .map(|(_, n)| *n)
                        .fold(v, u32::max)
                        .min(cap)
                });
                let mut seq = 0;
                let mut parent = &q.event;
                let mut units = if root.measured {
                    q.units.unwrap_or(root.units)
                } else {
                    root.units
                };
                if capacity > 0 {
                    if let Some(r) = current[source]
                        .iter()
                        .rev()
                        .find(|r| &r.operation == base && r.capacity > 0)
                    {
                        if r.sequence < r.capacity.min(capacity) {
                            capacity = capacity.min(r.capacity);
                            seq = r.sequence;
                            parent = r.parent.as_ref().ok_or(InvalidRequest)?;
                            units = 0;
                        }
                    }
                    seq += 1;
                    if let Some(resource) = &q.resource {
                        if current[source].iter().any(|r| {
                            r.parent.as_ref() == Some(parent)
                                && r.resource.as_ref() == Some(resource)
                        }) {
                            continue;
                        }
                    }
                }
                if units > num(&balances[source]["left"])? {
                    continue;
                }
                let mut costs = op.costs.clone();
                if units > 0 {
                    for (k, v) in &p.costs {
                        let n = costs.entry(k.clone()).or_default();
                        *n = n.checked_add(*v).ok_or(InvalidArtifact)?;
                    }
                }
                if costs.iter().any(|(k, n)| {
                    !allowed(k) || balances[k]["left"].as_u64().unwrap_or(0) < u64::from(*n)
                }) {
                    continue;
                }
                let mut receipts = vec![
                    json!({"actor":q.actor,"event":q.event,"pool":source,"window":balances[source]["window"],
                  "units":units,"operation":base,"parent":parent,"sequence":seq,"capacity":capacity,"resource":q.resource}),
                ];
                for (k, n) in costs {
                    receipts.push(json!({"actor":q.actor,"event":q.event,"pool":k,"window":balances[&k]["window"],"units":n}));
                }
                choices_for_op.push(json!({"source":source,"receipts":receipts}));
            }
            choices.insert(id, choices_for_op);
        }
        Ok(json!({"status":"quoted","balances":balances,"choices":choices}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn program(body: Value) -> Value {
        json!({"schema":"h4.action/1","proof":hash(&body),"ports":{"economy":body},"held":[]})
    }
    fn fixture() -> Value {
        program(
            json!({"pools":{"p":{"units":3,"label":"Budget","window":"step"},
            "s":{"units":1,"label":"Supply","window":"cycle"}},
          "operations":{"two":{"pools":["p"],"units":2,"own":true,"costs":{"s":1}},
          "one":{"pools":["p"],"units":1,"own":true,"children":1,"tiers":{"advanced":2}}},
          "modifiers":{"pause":{"deny":["p"]}}}),
        )
    }
    fn input() -> Value {
        json!({"actor":"a","owner":"a","event":"a1","windows":{"step":"t1","cycle":"r1"},"receipts":[],"features":["advanced"]})
    }
    #[test]
    fn atomic_and_scoped() {
        let p = Policy::admit(&fixture().to_string()).unwrap();
        let mut q = input();
        q["units"] = json!(1);
        let first = p.project(q.clone()).unwrap();
        assert_eq!(first["choices"]["two"][0]["receipts"][0]["units"], 2);
        q["receipts"] = first["choices"]["two"][0]["receipts"].clone();
        assert!(p.project(q.clone()).is_err());
        q["event"] = json!("a2");
        q["windows"]["step"] = json!("t2");
        let second = p.project(q.clone()).unwrap();
        assert_eq!(second["choices"]["two"], json!([]));
        assert_eq!(second["balances"]["p"]["left"], 3);
        q["windows"]["cycle"] = json!("r2");
        assert_eq!(
            p.project(q.clone()).unwrap()["choices"]["two"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        q["actor"] = json!("b");
        assert!(p.project(q).is_err());
    }
    #[test]
    fn nested_does_not_double_pay() {
        let p = Policy::admit(&fixture().to_string()).unwrap();
        let mut q = input();
        q["resource"] = json!("r");
        q["receipts"] = p.project(q.clone()).unwrap()["choices"]["one"][0]["receipts"].clone();
        q["event"] = json!("a2");
        assert_eq!(p.project(q.clone()).unwrap()["choices"]["one"], json!([]));
        q["resource"] = json!("other");
        let second = p.project(q.clone()).unwrap();
        let debit = &second["choices"]["one"][0]["receipts"][0];
        assert_eq!(debit["parent"], "a1");
        assert_eq!(debit["sequence"], 2);
        assert_eq!(debit["units"], 0);
        q["features"] = json!(["pause"]);
        assert_eq!(p.project(q).unwrap()["choices"]["one"], json!([]));
    }
    #[test]
    fn reject_unknown_cost_and_drift() {
        let mut x = fixture();
        x["ports"]["economy"]["operations"]["two"]["units"] = json!(1);
        assert!(Policy::admit(&x.to_string()).is_err());
        x["ports"]["economy"]["operations"]["two"]["costs"]["unknown"] = json!(1);
        x["proof"] = json!(hash(&x["ports"]["economy"]));
        assert!(Policy::admit(&x.to_string()).is_err());
    }
}
pub mod activated;
pub mod funding;
pub mod standard;
