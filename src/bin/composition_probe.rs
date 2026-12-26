//! Offline only. The gate supplies an independent program digest and the trusted policy directory.
use rulesengine::{
    damage::allocation,
    lifecycle::subscriptions::{self, life},
};
use serde_json::Value;
use std::{
    env, fs,
    io::{self, Read},
    path::PathBuf,
};

fn main() {
    let dir = PathBuf::from(env::args_os().nth(1).expect("policy directory"));
    let read = |name: &str| fs::read_to_string(dir.join(name)).expect("policy");
    let policy = allocation::admit(&read("allocation.json")).expect("allocation");
    let sub = subscriptions::admit(&read("subscriptions.json")).expect("subscription");
    let rules = life::admit(&read("life.json"), &sub).expect("life");
    let pin = env::args().nth(2).expect("program set pin");
    let mut s = String::new();
    io::stdin()
        .take(4 * 1024 * 1024)
        .read_to_string(&mut s)
        .unwrap();
    let batch: Value = serde_json::from_str(&s).expect("batch");
    let result = life::composition::batch(&rules, &policy, &pin, &batch).expect("trusted batch");
    println!("{}", result);
}
