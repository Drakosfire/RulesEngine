//! Offline harness for the same life policy on one occurrence or an actor history.
use rulesengine::{
    damage::{self, allocation},
    lifecycle::{
        self,
        subscriptions::{self, life},
    },
};
use std::{env, fs};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args().collect();
    if args.len() < 6 {
        return Err(
            "expected life, subscriptions, allocation, mode or spell, input and optional effects"
                .into(),
        );
    }
    let sub = subscriptions::admit(&fs::read_to_string(&args[2])?).map_err(|e| format!("{e:?}"))?;
    let policy = allocation::admit(&fs::read_to_string(&args[3])?).map_err(|e| format!("{e:?}"))?;
    let life = life::admit(&fs::read_to_string(&args[1])?, &sub).map_err(|e| format!("{e:?}"))?;
    let raw = fs::read(&args[5])?;
    if raw.len() > 4194304 {
        return Err("input too large".into());
    }
    let result = if args[4] == "--history" {
        life.replay(&policy, serde_json::from_slice(&raw)?)
    } else {
        let mut effects = vec![];
        for path in &args[6..] {
            effects
                .push(lifecycle::admit(&fs::read_to_string(path)?).map_err(|e| format!("{e:?}"))?)
        }
        let spell = if args[4] == "--fixtures" {
            None
        } else {
            Some(damage::admit(&fs::read_to_string(&args[4])?).map_err(|e| format!("{e:?}"))?)
        };
        life.resolve(
            &sub,
            &policy,
            spell.as_ref(),
            &effects,
            serde_json::from_slice(&raw)?,
        )
    }
    .map_err(|e| format!("{e:?}"))?;
    println!("{result}");
    Ok(())
}
