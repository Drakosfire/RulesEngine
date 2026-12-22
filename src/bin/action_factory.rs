//! Controls only. Supply a catalog, pinned lifecycle program and event.
use std::{env, fs};
fn main() -> Result<(), String> {
    let args: Vec<_> = env::args().skip(1).collect();
    if args.len() != 3 {
        return Err("expected catalog, lifecycle and event".into());
    }
    let read = |i: usize| fs::read_to_string(&args[i]).map_err(|e| e.to_string());
    let raw = read(2)?;
    if raw.len() > 4194304 {
        return Err("oversize".into());
    }
    let result = rulesengine::action_factory::construct(
        &read(0)?,
        &read(1)?,
        serde_json::from_str(&raw).map_err(|e| e.to_string())?,
    )
    .map_err(|e| format!("{e:?}"))?;
    println!("{result}");
    Ok(())
}
