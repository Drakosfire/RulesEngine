//! Capacity lookup only. A balance, payment, or grant needs separate evidence.
use super::{json, BTreeMap, BTreeSet, Deserialize, Track, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    fields: Vec<String>,
    divisor: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Uniform {
    count: String,
    tier: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Pools {
    minimum: usize,
    rounding: String,
    sources: BTreeMap<String, Source>,
    independent: BTreeMap<String, Uniform>,
    schedule: Vec<Vec<Option<u32>>>,
}

type Row = BTreeMap<String, Option<String>>;

fn read(row: &Row, field: &str) -> Option<u32> {
    row.get(field)?.as_ref()?.parse().ok().filter(|&n| n > 0)
}

impl Pools {
    pub(super) fn independent_owners(&self) -> impl Iterator<Item = &String> {
        self.independent.keys()
    }

    pub(super) fn validate(&self, tracks: &BTreeMap<String, Track>, depth: usize) -> Option<()> {
        let width = self.schedule.first()?.len();
        if self.minimum != 2
            || self.rounding != "ceil_agreement"
            || self.sources.is_empty()
            || self.schedule.len() != depth
            || width == 0
            || self
                .schedule
                .iter()
                .any(|r| r.len() != width || !r.iter().any(Option::is_some) || r.contains(&Some(0)))
        {
            return None;
        }
        for (key, source) in &self.sources {
            if self.independent.contains_key(key)
                || source.divisor == 0
                || source.fields.is_empty()
                || source.fields.len() > width
                || source.fields.iter().collect::<BTreeSet<_>>().len() != source.fields.len()
            {
                return None;
            }
            for row in &tracks.get(key)?.rows {
                let mut present = false;
                for field in &source.fields {
                    if row.get(field)?.is_some() {
                        read(row, field)?;
                        present = true;
                    }
                }
                if !present {
                    return None;
                }
            }
        }
        for (key, lane) in &self.independent {
            if lane.count == lane.tier {
                return None;
            }
            for row in &tracks.get(key)?.rows {
                read(row, &lane.count)?;
                if read(row, &lane.tier)? as usize > width {
                    return None;
                }
            }
        }
        Some(())
    }

    pub(super) fn covers<'a>(&self, keys: impl Iterator<Item = &'a String>) -> bool {
        keys.collect::<BTreeSet<_>>()
            == self.sources.keys().chain(self.independent.keys()).collect()
    }

    pub(super) fn local_ceiling(&self, key: &str, row: &Row) -> Option<u32> {
        if let Some(lane) = self.independent.get(key) {
            return read(row, &lane.tier);
        }
        let mut highest = 0;
        for (index, field) in self.sources.get(key)?.fields.iter().enumerate() {
            if row.get(field)?.is_some() {
                // One ceiling cannot describe a discontinuous schedule.
                if index != highest {
                    return None;
                }
                read(row, field)?;
                highest += 1;
            }
        }
        if highest == 0 {
            None
        } else {
            u32::try_from(highest).ok()
        }
    }

    pub(super) fn lookup(
        &self,
        ranks: &[(String, usize)],
        local: &BTreeMap<String, &Row>,
    ) -> Option<Value> {
        let mut independent = BTreeMap::new();
        let mut owners = BTreeMap::new();
        for (key, rank) in ranks {
            let row = local.get(key)?;
            if let Some(lane) = self.independent.get(key) {
                independent.insert(key, [read(row, &lane.tier)?, read(row, &lane.count)?]);
            }
            if let Some(source) = self.sources.get(key) {
                owners.insert(key, (*rank, source));
            }
        }
        let keys: Vec<_> = owners.keys().copied().collect();
        let shared = if owners.is_empty() {
            Value::Null
        } else if owners.len() < self.minimum {
            let (rank, source) = owners.values().next()?;
            let row = local.get(keys[0])?;
            // Missing tiers were validated as explicit nulls at admission.
            let counts: Vec<_> = source.fields.iter().map(|f| read(row, f)).collect();
            json!({"owners":keys,"rank":rank,"counts":counts})
        } else {
            // Keep both possible rounding orders exact. Never adjudicate silently.
            let (mut numerator, mut denominator, mut separate) = (0u128, 1u128, 0u128);
            for &(rank, source) in owners.values() {
                let d = u128::from(source.divisor);
                let r = rank as u128;
                separate = separate.checked_add(r.div_ceil(d))?;
                numerator = numerator
                    .checked_mul(d)?
                    .checked_add(r.checked_mul(denominator)?)?;
                denominator = denominator.checked_mul(d)?;
            }
            let combined = numerator.div_ceil(denominator);
            if combined != separate {
                json!({"owners":keys,"held":true})
            } else {
                let rank = usize::try_from(combined).ok()?;
                let counts = self.schedule.get(rank.checked_sub(1)?)?;
                json!({"owners":keys,"rank":rank,"counts":counts})
            }
        };
        Some(json!({"independent":independent,"shared":shared}))
    }
}
