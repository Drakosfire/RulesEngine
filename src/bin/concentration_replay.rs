//! Offline adapter. Each input is a complete replayable proposal, never a write.
use rulesengine::{
    damage::{
        self,
        allocation::{self, State},
    },
    lifecycle::{
        self,
        subscriptions::{self, Fixture, Request},
    },
};
use serde::Deserialize;
use std::{env, fs};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trial {
    request: Request,
    hit: Fixture,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    request: Request,
    cast: damage::Cast,
    states: Vec<State>,
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().collect();
    if args.len() < 6 {
        return Err("expected subscription, allocation, damage program or --fixtures, input and lifecycle programs".into());
    }
    let sub = subscriptions::admit(&fs::read_to_string(&args[1])?).map_err(|e| format!("{e:?}"))?;
    let policy = allocation::admit(&fs::read_to_string(&args[2])?).map_err(|e| format!("{e:?}"))?;
    let raw = fs::read(&args[4])?;
    if raw.len() > 4194304 {
        return Err("batch too large".into());
    }
    let mut effects = vec![];
    for file in &args[5..] {
        effects.push(lifecycle::admit(&fs::read_to_string(file)?).map_err(|e| format!("{e:?}"))?);
    }
    let result = if args[3] == "--fixtures" {
        let t: Trial = serde_json::from_slice(&raw)?;
        sub.fixture(&policy, &effects, t.request, t.hit)
    } else {
        let damage = damage::admit(&fs::read_to_string(&args[3])?).map_err(|e| format!("{e:?}"))?;
        let b: Batch = serde_json::from_slice(&raw)?;
        sub.spell(&policy, &damage, &effects, b.request, b.cast, b.states)
    }
    .map_err(|e| format!("{e:?}"))?;
    println!("{result}");
    Ok(())
}
