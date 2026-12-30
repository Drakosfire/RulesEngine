//! Derive accrued capacity even when an amount depends on missing history.
//! Explicit gains omit the initial award. Rank snapshots have a constant score.
//! Completed assignment histories can instead supply earned modifier changes.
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

    fn gain(&self, term: &Term, offset: i32, observed: Option<&Gain>) -> Option<(i32, bool)> {
        match observed {
            Some(Gain::Roll(face)) => {
                if !(1..=term.faces).contains(face) {
                    return None;
                }
                Some((
                    i32::from(*face).checked_add(offset)?.max(self.minimum),
                    false,
                ))
            }
            Some(Gain::Method(Fixed::Fixed)) | None => {
                let amount = i32::from(term.fixed).checked_add(offset)?;
                Some((amount, amount < self.minimum))
            }
        }
    }

    pub(super) fn offset(&self, scores: &BTreeMap<String, usize>) -> Option<i32> {
        self.modifiers
            .get(scores.get(&self.attribute)?.checked_sub(1)?)
            .copied()
    }

    // The compiled growth basis requires positive changes to credit every
    // attained rank. A floor that applied to a rolled gain stays in effect.
    pub(super) fn history(
        &self,
        order: &[String],
        mut offset: i32,
        mut changes: BTreeMap<usize, i32>,
        gains: &[Gain],
    ) -> Option<Value> {
        let (first, rest) = order.split_first()?;
        if gains.len() != rest.len() {
            return None;
        }
        let term = self.sources.get(first)?;
        let mut pools = BTreeMap::from([(term.faces, self.units)]);
        let mut history = Vec::new();
        let mut base = i32::from(term.initial).checked_add(offset)?;
        let mut held = false;
        for (index, (method, source)) in gains.iter().zip(rest).enumerate() {
            let rank = index + 2;
            let term = self.sources.get(source)?;
            let count = pools.entry(term.faces).or_default();
            *count = count.checked_add(self.units)?;
            let (add, ambiguous) = self.gain(term, offset, Some(method))?;
            held |= ambiguous;
            let next = changes.remove(&rank).unwrap_or(offset);
            if next < offset {
                return None;
            }
            let credit = next
                .checked_sub(offset)?
                .checked_mul(i32::try_from(rank).ok()?)?;
            base = base.checked_add(add)?.checked_add(credit)?;
            history.push((rank, add, credit, base));
            offset = next;
        }
        if !changes.is_empty() {
            return None;
        }
        if held {
            return Some(json!({"pools":pools,"base":null,"hold":"fixed_below_minimum"}));
        }
        (base > 0).then(|| json!({"pools":pools,"base":base,"history":history}))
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
                let (add, held) = self.gain(term, offset, values.map(|v| &v[i]))?;
                ambiguous |= held;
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
    fn earned_offsets_keep_prior_floors_and_scale_at_the_award() {
        let rules = Progression::parse(body()).unwrap().growth.unwrap();
        let signal = rules
            .offset(&BTreeMap::from([("signal".into(), 1)]))
            .unwrap();
        let order = ["north".into(), "north".into(), "north".into()];
        let gains = [Gain::Roll(2), Gain::Method(Fixed::Fixed)];
        let got = rules
            .history(&order, signal, BTreeMap::from([(2, 1)]), &gains)
            .unwrap();
        assert_eq!(
            got,
            json!({"base":27,"history":[[2,2,10,19],[3,8,0,27]],"pools":{"14":6}})
        );
        for changes in [vec![(1, 0)], vec![(4, 1)], vec![(2, -5)]] {
            assert!(rules
                .history(&order, signal, changes.into_iter().collect(), &gains)
                .is_none());
        }
    }
    #[test]
    fn history_selects_each_local_source_before_combining_pools() {
        let mut input = body();
        input["growth"]["sources"]["south"]["faces"] = json!(6);
        let rules = Progression::parse(input).unwrap().growth.unwrap();
        let order = ["north".into(), "south".into(), "north".into()];
        let calc = |roll| {
            rules.history(
                &order,
                1,
                BTreeMap::new(),
                &[Gain::Roll(roll), Gain::Method(Fixed::Fixed)],
            )
        };
        assert!(calc(7).is_none());
        assert_eq!(
            calc(6).unwrap(),
            json!({"base":27,"history":[[2,7,0,19],[3,8,0,27]],"pools":{"14":4,"6":2}})
        );
        assert!(rules.history(&order, 1, BTreeMap::new(), &[]).is_none());
        let rules = Progression::parse(body()).unwrap().growth.unwrap();
        let got = rules
            .history(
                &order,
                1,
                BTreeMap::new(),
                &[Gain::Method(Fixed::Fixed), Gain::Roll(14)],
            )
            .unwrap();
        assert_eq!(
            got,
            json!({"base":32,"history":[[2,5,0,17],[3,15,0,32]],"pools":{"14":6}})
        );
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
