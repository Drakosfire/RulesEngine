//! Local, read-only interaction controls.
use rulesengine::{
    damage::{self, allocation},
    lifecycle::subscriptions::{
        self,
        life::{self, applicability},
    },
};
use std::{env, fs, path::PathBuf};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().collect();
    if args.len() != 4 {
        return Err("expected directory, damage artifact and trial".into());
    }
    let read =
        |name: &str| fs::read_to_string(PathBuf::from(&args[1]).join(format!("{name}.json")));
    let sub = subscriptions::admit(&read("subscriptions")?).map_err(|e| format!("{e:?}"))?;
    let life = life::admit(&read("life")?, &sub).map_err(|e| format!("{e:?}"))?;
    let policy = allocation::admit(&read("allocation")?).map_err(|e| format!("{e:?}"))?;
    let selectors = applicability::admit(&read("selectors")?).map_err(|e| format!("{e:?}"))?;
    let spell = damage::admit(&fs::read_to_string(&args[2])?).map_err(|e| format!("{e:?}"))?;
    let input = fs::read(&args[3])?;
    if input.len() > 4194304 {
        return Err("trial too large".into());
    }
    let engine = applicability::interactions::admit(&read("interactions")?, selectors)
        .map_err(|e| format!("{e:?}"))?;
    let result = engine
        .evaluate(
            &life,
            &sub,
            &policy,
            &spell,
            serde_json::from_slice(&input)?,
        )
        .map_err(|e| format!("{e:?}"))?;
    println!("{result}");
    Ok(())
}
