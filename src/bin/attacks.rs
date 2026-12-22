//! Read-only attacks. Optional local JSON lines mode admits the bundle once.
use rulesengine::{
    damage::allocation,
    lifecycle::subscriptions::{
        self,
        life::{self, applicability},
    },
};
use std::io::{self, BufRead, Write};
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
    let engine = applicability::interactions::admit(&read("interactions")?, selectors)
        .map_err(|e| format!("{e:?}"))?;
    let attacks = applicability::interactions::attacks::admit(&read("attacks")?, engine)
        .map_err(|e| format!("{e:?}"))?;
    if args[2] == "--stdio" {
        let mut output = io::stdout().lock();
        for line in io::stdin().lock().lines() {
            let line = line?;
            if line.len() > 4194304 {
                return Err("request too large".into());
            }
            let reply = serde_json::from_str(&line)
                .ok()
                .and_then(|v| attacks.evaluate(&life, &sub, &policy, v).ok())
                .unwrap_or_else(|| serde_json::json!({"status":"invalid"}));
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
        return Ok(());
    }
    let input = fs::read(&args[2])?;
    if input.len() > 4194304 {
        return Err("trial too large".into());
    }
    let result = attacks
        .evaluate(&life, &sub, &policy, serde_json::from_slice(&input)?)
        .map_err(|e| format!("{e:?}"))?;
    println!("{result}");
    Ok(())
}
