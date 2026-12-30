use rulesengine::consequences::Transitions;
use std::io::{self, BufRead};
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let raw = std::fs::read_to_string(&args[1]).expect("read pinned program");
    let policy = Transitions::install(&raw, &args[2]).expect("untrusted program");
    for line in io::stdin().lock().lines().map_while(Result::ok) {
        let out = serde_json::from_str(&line)
            .ok()
            .and_then(|q| policy.project(q));
        println!(
            "{}",
            out.unwrap_or_else(|| serde_json::json!({"hold":true}))
        );
    }
}
