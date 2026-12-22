//! Offline file adapter. Verification and evaluation remain pure library calls.
use rulesengine::{evaluate, validate_artifact};
use std::{env, fs};
fn main() -> Result<(), String> {
    let args: Vec<_> = env::args().collect();
    if args.len() != 3 {
        return Err("expected artifact and request array".into());
    }
    let raw = fs::read_to_string(&args[1]).map_err(|e| e.to_string())?;
    let rule = validate_artifact(&raw);
    #[cfg(feature = "controls")]
    let rule = rule.or_else(|_| rulesengine::validate_control(&raw));
    let rule = rule.map_err(|e| format!("{e:?}"))?;
    let requests: Vec<serde_json::Value> =
        serde_json::from_slice(&fs::read(&args[2]).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
    let output: Result<Vec<_>, _> = requests.iter().map(|r| evaluate(&rule, r)).collect();
    println!(
        "{}",
        serde_json::to_string(&output.map_err(|e| format!("{e:?}"))?).map_err(|e| e.to_string())?
    );
    Ok(())
}
