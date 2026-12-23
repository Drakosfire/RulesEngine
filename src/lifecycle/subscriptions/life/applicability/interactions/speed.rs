//! Read-only projection of already qualified casts on a trusted encounter timeline.
//! Ticks order events within the same elapsed second. Never derive time from initiative.
use super::*;

const PIN: &str = "0b6f7a48ae2da4dfcff688813c404e6c461d6e14b97db788114f09ad4452a768";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    target: String,
    base: Map<String, u32>,
    tick: u64,
    seconds: u64,
    // Last observed start on the active branch. Zero denotes no turn yet.
    last_start: Map<String, u64>,
    casts: Vec<Cast>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Cast {
    id: String,
    spell: String,
    source: String,
    targets: Vec<String>,
    ended: Set<String>,
    tick: u64,
    seconds: u64,
    slot: Option<u64>,
    trigger: String,
}

fn number(v: &Value) -> Result<u64> {
    v.as_u64().ok_or(InvalidArtifact)
}

fn active(c: &Cast, term: &Value, s: &Snapshot) -> Result<bool> {
    if term["trigger"] != c.trigger || term["special"] != true {
        return Err(InvalidRequest);
    }
    match term["expires"].as_str() {
        Some("elapsed") => {
            let slot = c.slot.ok_or(InvalidRequest)?;
            let targets = &term["targets"];
            let base = number(&targets["base_slot"])?;
            if !(base..=9).contains(&slot) {
                return Err(InvalidRequest);
            }
            let limit = number(&targets["base_targets"])?
                + (slot - base) * number(&targets["extra_targets_per_slot"])?;
            if c.targets.len() as u64 > limit {
                return Err(InvalidRequest);
            }
            Ok(s.seconds - c.seconds < number(&term["duration"]["seconds"])?)
        }
        Some("source_next_start") => {
            let start = *s.last_start.get(&c.source).ok_or(InvalidRequest)?;
            if c.targets.len() != 1 || c.slot.is_some() || start == c.tick {
                return Err(InvalidRequest);
            }
            Ok(start < c.tick)
        }
        _ => Err(InvalidArtifact),
    }
}

pub fn evaluate(artifact: &str, input: Value) -> Result<Value> {
    if crate::hex_sha256(artifact.as_bytes()) != PIN {
        return Err(InvalidArtifact);
    }
    let map: Value = serde_json::from_str(artifact).map_err(|_| InvalidArtifact)?;
    let s: Snapshot = serde_json::from_value(input).map_err(|_| InvalidRequest)?;
    if s.target.is_empty()
        || !s.base.contains_key("speed")
        || s.base.keys().any(String::is_empty)
        || s.last_start
            .iter()
            .any(|(actor, tick)| actor.is_empty() || *tick > s.tick)
    {
        return Err(InvalidRequest);
    }
    let mut rows = vec![];
    let mut deltas = Map::new();
    let mut ticks = Map::new();
    let mut ids = Set::new();
    for c in &s.casts {
        let targets: Set<_> = c.targets.iter().cloned().collect();
        if c.tick == 0
            || c.tick > s.tick
            || c.seconds > s.seconds
            || c.source.is_empty()
            || c.id.is_empty()
            || !ids.insert(&c.id)
            || ticks.insert(c.tick, c.seconds).is_some()
            || targets.is_empty()
            || targets.len() != c.targets.len()
            || targets.contains("")
            || !c.ended.is_subset(&targets)
        {
            return Err(InvalidRequest);
        }
        let term = &map["speed"][&c.spell];
        if !active(c, term, &s)? || !targets.contains(&s.target) || c.ended.contains(&s.target) {
            continue;
        }
        let delta = term["delta"].as_i64().ok_or(InvalidArtifact)?;
        deltas.insert(c.id.clone(), delta);
        rows.push(Instance {
            id: c.id.clone(),
            spell: c.spell.clone(),
            start: Some(c.tick),
            end: None,
            potency: Some(delta.unsigned_abs()),
            cast_order: None,
        });
    }
    if ticks
        .values()
        .zip(ticks.values().skip(1))
        .any(|(a, b)| a > b)
    {
        return Err(InvalidRequest);
    }
    // Both clocks already filtered. Reuse the existing potency/recency selector.
    let selection = select(&rows, None)?;
    if !selection.unresolved.is_empty() {
        return Err(InvalidRequest);
    }
    let delta: i64 = selection.applies.iter().map(|id| deltas[id]).sum();
    let effective = s
        .base
        .iter()
        .map(|(mode, base)| {
            let feet = i64::from(*base) + delta;
            Ok((
                mode,
                u32::try_from(feet.max(0)).map_err(|_| InvalidRequest)?,
            ))
        })
        .collect::<Result<Map<_, _>>>()?;
    Ok(json!({"effective":effective,"selection":selection}))
}
