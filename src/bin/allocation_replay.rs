//! Isolated fixture or spell batch. Never commit a partial batch.
use rulesengine::damage::{
    self,
    allocation::{self, State},
    Cast,
};
use serde::Deserialize;
use std::{collections::BTreeSet, env, fs};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    state: State,
    kind: String,
    incoming: u32,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    cast: Cast,
    states: Vec<State>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    ledger: BTreeSet<String>,
    events: Vec<Event>,
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().collect();
    if args.len() != 4 {
        return Err("expected policy, spell or --fixtures, and input".into());
    }
    let policy = allocation::admit(&fs::read_to_string(&args[1])?).map_err(|e| format!("{e:?}"))?;
    let raw = fs::read(&args[3])?;
    if raw.len() > 4194304 {
        return Err("batch too large".into());
    }
    if args[2] == "--fixtures" {
        let rows: Vec<Fixture> = serde_json::from_slice(&raw)?;
        let results = rows
            .into_iter()
            .map(|f| policy.allocate(f.state, &f.kind, f.incoming))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("{e:?}"))?;
        println!("{}", serde_json::to_string(&results)?);
    } else {
        let spell = damage::admit(&fs::read_to_string(&args[2])?).map_err(|e| format!("{e:?}"))?;
        let Batch { mut ledger, events } = serde_json::from_slice(&raw)?;
        if events.is_empty() {
            return Err("no events".into());
        }
        let results = events
            .into_iter()
            .map(|e| policy.resolve(&spell, e.cast, e.states, &mut ledger))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("{e:?}"))?;
        println!("{}", serde_json::json!({"ledger":ledger,"results":results}));
    }
    Ok(())
}
