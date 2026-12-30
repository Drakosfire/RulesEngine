//! Resolve independently owned limits using validated local rows.
use super::Track;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Limit {
    owner: String,
    rank: usize,
    column: String,
}

#[derive(Deserialize)]
#[serde(transparent)]
pub(super) struct Allowances(BTreeMap<String, Limit>);

fn read(cell: &Option<String>) -> Option<u16> {
    let s = cell.as_deref()?;
    let value = s.parse::<u16>().ok()?;
    (value > 0 && value.to_string() == s).then_some(value)
}

impl Allowances {
    pub(super) fn validate(&self, tracks: &BTreeMap<String, Track>) -> Option<()> {
        if self.0.is_empty() {
            return None;
        }
        let mut used = BTreeSet::new();
        for (source, term) in &self.0 {
            let table = &tracks.get(&term.owner)?.rows;
            if source.trim().is_empty()
                || term.column.trim().is_empty()
                || term.rank == 0
                || term.rank > table.len()
                || !used.insert((&term.owner, &term.column))
            {
                return None;
            }
            for (i, row) in table.iter().enumerate() {
                let cell = row.get(&term.column)?;
                if i + 1 >= term.rank {
                    read(cell)?;
                } else if cell.is_some() {
                    return None;
                }
            }
        }
        Some(())
    }

    pub(super) fn lookup(
        &self,
        local: &BTreeMap<String, &BTreeMap<String, Option<String>>>,
    ) -> Option<Value> {
        let mut values = serde_json::Map::new();
        for (source, term) in &self.0 {
            let Some(row) = local.get(&term.owner) else {
                continue;
            };
            let cell = row.get(&term.column)?;
            if cell.is_some() {
                let capacity = read(cell)?;
                values.insert(
                    source.clone(),
                    json!({"owner":term.owner,"column":term.column,"capacity":capacity}),
                );
            }
        }
        Some(Value::Object(values))
    }
}
