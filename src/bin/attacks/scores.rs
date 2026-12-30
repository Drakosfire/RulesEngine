//! Starting values from a finite multiset, price schedule or observed dice.
//! The accepted progression artifact supplies the derived modifier table.
use super::{json, BTreeMap, Deserialize, Digest, Progression, Sha256, Value};

const PIN: &str = "4b2f46aa7e9de9463e34b7be0a52e77bf93f0fd06b44823206976fb56e660a90";
type Values = BTreeMap<String, usize>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assignment {
    progression: String,
    axes: BTreeMap<String, String>,
    methods: Methods,
    domains: BTreeMap<String, Domain>,
    patterns: Vec<Vec<usize>>,
    cap: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Domain {
    allowed: Vec<String>,
    label: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Methods {
    array: Array,
    budget: Budget,
    roll: Roll,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Array {
    values: Vec<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Budget {
    costs: BTreeMap<usize, usize>,
    budget: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Roll {
    count: usize,
    sides: usize,
    keep: usize,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    base: Values,
    domain: String,
    delta: Values,
    method: String,
    rolls: Option<Vec<Vec<usize>>>,
}

fn sorted(mut values: Vec<usize>) -> Vec<usize> {
    values.sort_unstable();
    values
}

impl Assignment {
    pub(super) fn matches<'a>(&self, pin: &str, domains: impl Iterator<Item = &'a String>) -> bool {
        PIN == pin && self.domains.keys().eq(domains)
    }
    pub fn admit(raw: &str, ranks: &Progression, rank_pin: &str) -> Option<Self> {
        if format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN {
            return None;
        }
        let mut v: Value = serde_json::from_str(raw).ok()?;
        let a: Self = serde_json::from_value(v["ports"]["allocation"].take()).ok()?;
        if a.progression != rank_pin
            || a.cap > ranks.growth.as_ref()?.modifiers.len()
            || !a.axes.keys().eq(ranks.training.as_ref()?.axes.iter())
        {
            return None;
        }
        a.validate()?;
        Some(a)
    }
    fn validate(&self) -> Option<()> {
        let r = &self.methods.roll;
        if self.axes.is_empty()
            || self.domains.is_empty()
            || self.patterns.is_empty()
            || r.keep == 0
            || r.count < r.keep
            || r.sides == 0
            || self.cap == 0
            || self.methods.array.values.len() != self.axes.len()
            || self.methods.budget.costs.is_empty()
        {
            return None;
        }
        for d in self.domains.values() {
            if d.label.is_empty()
                || d.allowed.is_empty()
                || !d.allowed.windows(2).all(|w| w[0] < w[1])
                || d.allowed.iter().any(|k| !self.axes.contains_key(k))
                || self
                    .patterns
                    .iter()
                    .any(|row| row.len() != d.allowed.len() || !row.is_sorted())
            {
                return None;
            }
        }
        Some(())
    }
    pub fn lookup(&self, ranks: &Progression, input: Value) -> Option<Value> {
        self.assign(&ranks.growth.as_ref()?.modifiers, input)
    }
    fn totals(&self, rows: Vec<Vec<usize>>) -> Option<Vec<usize>> {
        if rows.len() != self.axes.len() {
            return None;
        }
        let r = &self.methods.roll;
        let mut totals = Vec::new();
        for row in rows {
            if row.len() != r.count || row.iter().any(|n| !(1..=r.sides).contains(n)) {
                return None;
            }
            totals.push(
                sorted(row)
                    .into_iter()
                    .rev()
                    .take(r.keep)
                    .try_fold(0usize, usize::checked_add)?,
            );
        }

        Some(totals)
    }
    fn assign(&self, table: &[i32], input: Value) -> Option<Value> {
        if input.as_object()?.len() == 1 && input.get("observations").is_some() {
            let rows = serde_json::from_value(input["observations"].clone()).ok()?;
            return Some(json!({"totals":self.totals(rows)?}));
        }
        let x: Input = serde_json::from_value(input).ok()?;
        let d = self.domains.get(&x.domain)?;
        if !x.base.keys().eq(self.axes.keys())
            || !x.delta.keys().eq(self.axes.keys())
            || x.delta
                .iter()
                .any(|(k, v)| *v > 0 && !d.allowed.contains(k))
        {
            return None;
        }
        let shape = sorted(d.allowed.iter().map(|k| x.delta[k]).collect());
        if !self.patterns.contains(&shape) {
            return None;
        }
        let values = sorted(x.base.values().copied().collect());
        let left = match (x.method.as_str(), x.rolls) {
            ("array", None) if values == sorted(self.methods.array.values.clone()) => None,
            ("budget", None) => {
                let b = &self.methods.budget;
                Some(
                    values
                        .iter()
                        .try_fold(b.budget, |left, v| left.checked_sub(*b.costs.get(v)?))?,
                )
            }
            ("roll", Some(rows)) => {
                let totals = self.totals(rows)?;
                if values != sorted(totals) {
                    return None;
                }
                None
            }
            _ => return None,
        };
        let mut scores = BTreeMap::new();
        let mut modifiers = BTreeMap::new();
        for (k, n) in &x.base {
            let total = n.checked_add(x.delta[k])?;
            if *n == 0 || total > self.cap {
                return None;
            }
            scores.insert(k, total);
            modifiers.insert(k, table.get(total.checked_sub(1)?)?);
        }
        Some(json!({"scores":scores,"modifiers":modifiers,"remaining":left}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn game() -> Assignment {
        serde_json::from_value(json!({"axes":{"heat":"Heat","force":"Force"},"progression":"demo",
    "methods":{"array":{"values":[2,2]},"budget":{"budget":4,"costs":{"1":0,"2":2,"3":4}},"roll":{"count":2,"keep":1,"sides":4}},
    "patterns":[[0,1]],"cap":4,"domains":{"drive":{"allowed":["force","heat"],"label":"Drive"}}})).unwrap()
    }
    #[test]
    fn observed_groups_keep_order_and_require_all_faces() {
        let p = game();
        let ask = |q| p.assign(&[], q);
        assert_eq!(
            ask(json!({"observations":[[4,1],[1,3]]})),
            Some(json!({"totals":[4,3]}))
        );
        for x in [
            json!([]),
            json!([[1, 2]]),
            json!([[4, 1], [3, 0]]),
            json!([[4, 1], [3, 5]]),
            json!([[2, 2], [3, true]]),
            json!([[4, 1], [3]]),
        ] {
            assert!(ask(json!({"observations":x})).is_none());
        }
        assert!(ask(json!({"observations":[[4,1],[1,3]],"method":"roll"})).is_none());
    }
    #[test]
    fn independent_observations() {
        let profile = game();
        profile.validate().unwrap();
        let ask = |v: Value| profile.assign(&[-2, 1, 4, 7], v);
        let mut input = json!({"method":"array","base":{"heat":2,"force":2},"delta":{"heat":1,"force":0},"domain":"drive"});
        assert_eq!(
            ask(input.clone()).unwrap(),
            json!({"scores":{"heat":3,"force":2},"modifiers":{"heat":4,"force":1},"remaining":null})
        );
        input["base"]["heat"] = json!(3);
        assert!(ask(input.clone()).is_none());
        input["method"] = json!("budget");
        assert!(ask(input.clone()).is_none());
        input["base"]["heat"] = json!(1);
        assert_eq!(ask(input.clone()).unwrap()["remaining"], 2);
        input["method"] = json!("roll");
        assert!(ask(input.clone()).is_none());
        input["rolls"] = json!([[1, 1], [1, 2]]);
        assert!(ask(input.clone()).is_some());
        input["base"]["heat"] = json!(4);
        input["rolls"] = json!([[1, 4], [1, 2]]);
        assert!(ask(input.clone()).is_none());
        input["delta"] = json!({"heat":0,"force":1});
        assert!(ask(input.clone()).is_some());
        input["delta"]["heat"] = json!(true);
        assert!(ask(input).is_none());
    }
}
