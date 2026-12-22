//! Offline batch. Print only after all events validate.
use rulesengine::damage::{admit, Cast};
use serde::Deserialize;
use std::{collections::BTreeSet, env, fs};
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Batch {
    ledger: BTreeSet<String>,
    casts: Vec<Cast>,
}
fn main() -> Result<(), String> {
    let args: Vec<_> = env::args().collect();
    if args.len() != 3 {
        return Err("expected program and batch".into());
    }
    let program = admit(&fs::read_to_string(&args[1]).map_err(|e| e.to_string())?)
        .map_err(|e| format!("{e:?}"))?;
    let raw = fs::read(&args[2]).map_err(|e| e.to_string())?;
    if raw.len() > 4194304 {
        return Err("batch too large".into());
    }
    let Batch { mut ledger, casts } = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    if casts.is_empty() {
        return Err("empty batch".into());
    }
    let proposals = casts
        .into_iter()
        .map(|cast| program.resolve(cast, &mut ledger))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("{e:?}"))?;
    println!(
        "{}",
        serde_json::json!({"proposals":proposals,"ledger":ledger})
    );
    Ok(())
}
