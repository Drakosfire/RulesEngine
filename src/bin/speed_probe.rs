//! Controls only. Read a canonical speed comparison and one host query.
use std::{env, fs};
fn main() -> Result<(), String> {
    let [file, input]: [String; 2] = env::args()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "artifact query")?;
    let read = |name: String| fs::read_to_string(name).map_err(|e| e.to_string());
    let query = serde_json::from_str(&read(input)?).map_err(|e| e.to_string())?;
    let result =
        rulesengine::lifecycle::subscriptions::life::applicability::interactions::speed::evaluate(
            &read(file)?,
            query,
        )
        .map_err(|e| format!("{e:?}"))?;
    println!("{result}");
    Ok(())
}
