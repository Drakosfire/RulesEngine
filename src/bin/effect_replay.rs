//! File boundary for offline request and trace batches.
use rulesengine::lifecycle::{admit, replay, Encounter};
use std::{env, fs};
fn main() -> Result<(), String> {
    let args: Vec<_> = env::args().collect();
    if args.len() != 3 {
        return Err("expected program and encounters".into());
    }
    let rule = admit(&fs::read_to_string(&args[1]).map_err(|e| e.to_string())?)
        .map_err(|e| format!("{e:?}"))?;
    let data = fs::read(&args[2]).map_err(|e| e.to_string())?;
    if data.len() > 4_194_304 {
        return Err("batch size".into());
    }
    let requests: Vec<Encounter> = serde_json::from_slice(&data).map_err(|e| e.to_string())?;
    if requests.len() > 64 {
        return Err("too many encounters".into());
    }
    let results: Result<Vec<_>, _> = requests.iter().map(|r| replay(&rule, r)).collect();
    println!(
        "{}",
        serde_json::to_string(&results.map_err(|e| format!("{e:?}"))?).map_err(|e| e.to_string())?
    );
    Ok(())
}
