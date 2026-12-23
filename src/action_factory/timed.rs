//! The host supplies encounter candidates and confirms touch and components.
//! No roll, target inference or resource mutation occurs here.
use super::*;

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    action: String,
    occurrence: String,
    version: String,
    actor: String,
    cast: String,
    revision: u64,
    turn_spends: u64,
    caps: BTreeMap<String, u64>,
    remaining: BTreeMap<String, u64>,
    slot: u64,
    eligible: Vec<String>,
    targets: Vec<String>,
    confirmed: bool,
    #[serde(default)]
    willing: bool,
    #[serde(default)]
    consume_material: bool,
}

pub(super) fn resolve(
    spec: &Value,
    input: &Value,
    level: Value,
    payment: Value,
) -> Result<Value, EvaluationError> {
    let q: Request = serde_json::from_value(input.clone()).map_err(|_| InvalidRequest)?;
    let change = &spec["change"];
    if spec["price"] != 1
        || spec["turn_limit"] != 1
        || spec["concentration"] != false
        || spec["casting_time"] != "Action"
        || spec["range"] != "Touch"
        || change["expires"] != "elapsed"
        || !(1..=2147483647).contains(&number(&change["remaining_cycles"])?)
        || spec["seconds"] != 6 * number(&change["remaining_cycles"])?
    {
        return Err(InvalidArtifact);
    }
    let sense = change["kind"] == "grant_sense";
    if sense {
        if spec["requires_willing"] != true
            || spec["base_targets"] != 1
            || spec["extra_targets_per_slot"] != 0
            || number(&change["feet"])? == 0
            || !change["capabilities"].is_object()
            || (!spec["material"].is_null()
                && (spec["material"]["consumed"] != true
                    || number(&spec["material"]["minimum_gp"])? == 0))
        {
            return Err(InvalidArtifact);
        }
    } else if change["kind"] != "increase_speed"
        || change["include_special"] != true
        || !(1..=100).contains(&number(&change["feet"])?)
        || spec["ranking"]["same_spell_combines"] != false
        || spec["ranking"]["distinct_spell_effects_add"] != true
        || spec["ranking"]["same_spell_priority"] != json!(["potency", "recency"])
    {
        return Err(InvalidArtifact);
    }
    let components = text(&spec["components"])?;
    let program = text(&spec["program"])?;
    let extra = q
        .slot
        .checked_sub(number(&spec["level"])?)
        .ok_or(InvalidRequest)?;
    let count = number(&spec["extra_targets_per_slot"])?
        .checked_mul(extra)
        .and_then(|v| v.checked_add(spec["base_targets"].as_u64()?))
        .ok_or(InvalidArtifact)?;
    if !(1..=9).contains(&count) {
        return Err(InvalidArtifact);
    }
    let eligible: BTreeSet<_> = q.eligible.iter().collect();
    if q.willing != (sense && q.confirmed)
        || q.consume_material != (sense && q.confirmed && !spec["material"].is_null())
        || q.revision == 0
        || q.turn_spends != 0
        || q.slot != level["slot"]
        || q.caps.is_empty()
        || q.remaining.is_empty()
        || [&q.actor, &q.cast, &q.action, &q.version, &q.occurrence]
            .iter()
            .any(|s| s.trim().is_empty())
        || eligible.len() != q.eligible.len()
        || eligible.iter().any(|x| x.trim().is_empty())
        || q.targets.len() as u64 > count
        || q.targets.iter().collect::<BTreeSet<_>>().len() != q.targets.len()
        || q.targets.iter().any(|id| !eligible.contains(id))
    {
        return Err(InvalidRequest);
    }
    if eligible.is_empty() {
        return Ok(hold("eligible creatures"));
    }
    if !q.confirmed {
        if !q.targets.is_empty() {
            return Err(InvalidRequest);
        }
        let mut ask = json!({"status":"ask","program":program,"request":digest(input),
            "decision":{"kind":"targets","timed":true,"count":count,"eligible":q.eligible,
            "components":components,"casting_time":spec["casting_time"],"change":change,"seconds":spec["seconds"]}});
        if sense {
            ask["decision"]["requires_willing"] = json!(true);
            ask["decision"]["material"] = spec["material"].clone();
        }
        return Ok(ask);
    }
    if q.targets.is_empty() {
        return Err(InvalidRequest);
    }
    Ok(
        json!({"status":"proposal","program":program,"cast":q.cast,"actor":q.actor,"action":q.action,
        "revision":q.revision,"targets":q.targets,"change":change,"payment":payment,"request":digest(input)}),
    )
}
