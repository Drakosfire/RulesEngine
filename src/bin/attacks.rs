//! Local, read-only attack controls.
use rulesengine::{
    damage::allocation,
    lifecycle::subscriptions::{
        self,
        life::{self, applicability},
    },
};
use std::{env, fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().collect();
    if args.len() != 3 {
        return Err("expected directory and trial".into());
    }
    let read =
        |name: &str| fs::read_to_string(PathBuf::from(&args[1]).join(format!("{name}.json")));
    let sub = subscriptions::admit(&read("subscriptions")?).map_err(|e| format!("{e:?}"))?;
    let life = life::admit(&read("life")?, &sub).map_err(|e| format!("{e:?}"))?;
    let policy = allocation::admit(&read("allocation")?).map_err(|e| format!("{e:?}"))?;
    let selectors = applicability::admit(&read("selectors")?).map_err(|e| format!("{e:?}"))?;
    let input = fs::read(&args[2])?;
    if input.len() > 4194304 {
        return Err("trial too large".into());
    }
    let engine = applicability::interactions::admit(&read("interactions")?, selectors)
        .map_err(|e| format!("{e:?}"))?;
    let attacks = applicability::interactions::attacks::admit(&read("attacks")?, engine)
        .map_err(|e| format!("{e:?}"))?;
    let result = attacks
        .evaluate(&life, &sub, &policy, serde_json::from_slice(&input)?)
        .map_err(|e| format!("{e:?}"))?;
    println!("{result}");
    Ok(())
}
