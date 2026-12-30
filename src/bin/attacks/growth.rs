//! Derive accrued capacity even when an amount depends on missing history.
//! Explicit gains are per-source, omit the initial award and use a constant score.
use super::{json, BTreeMap, Deserialize, Track, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Profile {
    sources: BTreeMap<String, Term>,
    attribute: String,
    pub(super) modifiers: Vec<i32>,
    minimum: i32,
    units: usize,
    initial: String,
    fixed_below: String,
    pool: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Term {
    faces: u16,
    initial: u16,
    fixed: u16,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase", untagged)]
pub(super) enum Gain {
    Roll(u16),
    Method(Fixed),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Fixed {
    Fixed,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, untagged)]
pub(super) enum Observation {
    Amount {
        first: String,
        score: usize,
        gains: Vec<(String, Vec<Gain>)>,
    },
    Reference {
        first: Option<String>,
        score: Option<usize>,
    },
}

impl Profile {
    pub(super) fn validate(&self, tracks: &BTreeMap<String, Track>) -> Option<()> {
        if self.initial != "once"
            || self.fixed_below != "hold"
            || self.pool != "faces"
            || self.modifiers.is_empty()
            || self.attribute.trim().is_empty()
            || self.units == 0
            || self.minimum < 1
            || !self.sources.keys().eq(tracks.keys())
            || self
                .sources
                .values()
                .any(|t| t.faces == 0 || t.initial == 0 || t.fixed == 0)
        {
            return None;
        }
        Some(())
    }

    pub(super) fn lookup(&self, ranks: &[(String, usize)], obs: &Observation) -> Option<Value> {
        let mut pools = BTreeMap::<u16, usize>::new();
        for (key, n) in ranks {
            let slot = pools.entry(self.sources.get(key)?.faces).or_default();
            *slot = slot.checked_add(n.checked_mul(self.units)?)?;
        }
        let held = |why: &str| Some(json!({"pools":pools,"base":null,"hold":why}));
        let (first, score, observed) = match obs {
            Observation::Reference { first, score } => (first.as_ref(), *score, None),
            Observation::Amount {
                first,
                score,
                gains,
            } => (Some(first), Some(*score), Some(gains)),
        };
        let offset = match score {
            Some(s) => Some(*self.modifiers.get(s.checked_sub(1)?)?),
            None => None,
        };
        let Some(first) = first else {
            return held("initial_source");
        };
        if !ranks.iter().any(|(k, _)| k == first) {
            return None;
        }
        let Some(offset) = offset else {
            return held("score");
        };
        let mut by_source = BTreeMap::new();
        if let Some(groups) = observed {
            if groups.len() != ranks.len() {
                return None;
            }
            for (key, values) in groups {
                if by_source.insert(key, values).is_some() {
                    return None;
                }
            }
        }
        let mut base = i32::from(self.sources.get(first)?.initial).checked_add(offset)?;
        let mut ambiguous = false;
        for (key, n) in ranks {
            let term = self.sources.get(key)?;
            let count = n.checked_sub(usize::from(key == first))?;
            let values = by_source.remove(key);
            if observed.is_some() && values?.len() != count {
                return None;
            }
            for i in 0..count {
                let add = match values.map(|v| &v[i]) {
                    Some(Gain::Roll(face)) => {
                        if !(1..=term.faces).contains(face) {
                            return None;
                        }
                        i32::from(*face).checked_add(offset)?.max(self.minimum)
                    }
                    Some(Gain::Method(Fixed::Fixed)) | None => {
                        let amount = i32::from(term.fixed).checked_add(offset)?;
                        ambiguous |= amount < self.minimum;
                        amount
                    }
                };
                base = base.checked_add(add)?;
            }
        }
        if ambiguous {
            return held("fixed_below_minimum");
        }
        (base > 0).then(|| json!({"pools":pools,"base":base}))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Progression;
    use super::*;
    fn body() -> Value {
        json!({"aggregate":"sum","levels":[{"threshold":0,"bonus":0},{"threshold":4,"bonus":0},{"threshold":7,"bonus":0}],"tracks":{"north":{"table":"a","rows":[{},{},{}]},"south":{"table":"b","rows":[{},{},{}]}},
        "growth":{"sources":{"north":{"faces":14,"initial":11,"fixed":7},"south":{"faces":14,"initial":5,"fixed":4}},
        "attribute":"signal","modifiers":[-4,1],"minimum":2,"units":2,"initial":"once","pool":"faces","fixed_below":"hold"}})
    }

    #[test]
    fn local_awards_and_combined_capacity() {
        let p = Progression::parse(body()).unwrap();
        let ask =
            |g: Value| p.lookup(json!({"ranks":[["south",1],["north",2]],"total":3,"growth":g}));
        assert_eq!(
            ask(json!({})).unwrap(),
            json!({"pools":{"14":6},"hold":"initial_source","base":null})
        );
        assert_eq!(ask(json!({"first":"north"})).unwrap()["hold"], "score");
        assert_eq!(ask(json!({"first":"north","score":2})).unwrap()["base"], 25);
        assert_eq!(ask(json!({"first":"south","score":2})).unwrap()["base"], 22);
        assert_eq!(
            ask(json!({"first":"north","score":1})).unwrap()["hold"],
            "fixed_below_minimum"
        );
        assert_eq!(
            ask(json!({"first":"north","score":1,"gains":[["north",["fixed"]],["south",[1]]]}))
                .unwrap()["base"],
            12
        );
        for bad in [
            json!({"first":"east","score":2}),
            json!({"score":0}),
            json!({"first":"north","score":3}),
            json!({"first":"north","score":2,"gains":null}),
            json!({"first":"north","score":2,"gains":[["north",[4]],["north",[5]]]}),
            json!({"first":"north","score":2,"gains":[["north",[1,2]],["south",[]]]}),
            json!({"first":"north","score":1,"gains":[["south",["fixed"]],["north",[15]]]}),
            json!({"first":"north","score":2,"gains":[["north",[0]],["south",[5]]]}),
        ] {
            assert!(ask(bad.clone()).is_none(), "{bad}")
        }
    }

    #[test]
    fn require_complete_sources() {
        for (k, bad) in [
            ("sources", json!({})),
            ("initial", json!("all")),
            ("fixed_below", json!("infer")),
            ("units", json!(0)),
            ("pool", json!("all")),
        ] {
            let mut b = body();
            b["growth"][k] = bad;
            assert!(Progression::parse(b).is_none());
        }
    }
}
