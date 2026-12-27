//! Read-only eligibility, never a payment or an interruption. The host supplies
//! a trusted event and its open decision, actor ledger and accepted grant.
use super::*;
use serde::Deserialize;

const PIN: &str = "922ecada40441bcbceae171a4d9a9e74de8780f50fbf6f2ed05613e32d6756cd";

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Trigger {
    DamageTaken {
        source: String,
        recipient: String,
        taken: u32,
    },
    Fall {
        subject: String,
    },
}

impl Trigger {
    fn matches(&self, kind: &str) -> bool {
        match self {
            Self::DamageTaken { taken, .. } => kind == "damage_taken" && *taken > 0,
            Self::Fall { .. } => kind == "fall",
        }
    }

    fn participant(&self, role: &str) -> Result<&str, EvaluationError> {
        match (self, role) {
            (Self::DamageTaken { source, .. }, "source") => Ok(source),
            (Self::DamageTaken { recipient, .. }, "recipient") => Ok(recipient),
            (Self::Fall { subject }, "subject") => Ok(subject),
            _ => Err(InvalidRequest),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Event {
    id: String,
    revision: u64,
    turn_start: u64,
    trigger: Trigger,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sight {
    creature: String,
    visible: bool,
    distance_feet: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    revision: u64,
    turn_start: u64,
    cursor: u64,
    processed: u64,
    actor: String,
    creatures: BTreeSet<String>,
    // Zero denotes the initial window before the actor's first turn.
    own_start: u64,
    last_reaction: u64,
    last_slot: u64,
    can_react: bool,
    open_event_digest: String,
    resolved: BTreeSet<String>,
    authorized_pools: Vec<String>,
    remaining: BTreeMap<String, u32>,
}

pub(crate) fn unused(last: u64, own_start: u64) -> bool {
    last == 0 || last < own_start
}

fn available(s: &Snapshot, e: &Event) -> bool {
    s.revision > 0
        && s.revision == e.revision
        && s.cursor == s.processed
        && s.turn_start > 0
        && s.turn_start == e.turn_start
        && s.turn_start <= s.cursor
        && s.own_start <= s.turn_start
        && unused(s.last_reaction, s.own_start)
        && s.last_slot <= s.cursor
        && s.can_react
        && !s.actor.trim().is_empty()
        && s.creatures.contains(&s.actor)
        && !e.id.trim().is_empty()
        && !s.resolved.contains(&e.id)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    snapshot: Snapshot,
    event: Event,
    sight: Option<Sight>,
    grant: Value,
}

pub fn eligible(artifact: &str, raw: Value) -> Result<Value, EvaluationError> {
    let rule = parsed_and_verified(artifact, &[PIN])?;
    evaluate_window(&rule.body["decision"]["routes"], &rule.artifact_digest, raw)
}

pub(crate) fn evaluate_window(
    routes: &Value,
    pin: &str,
    raw: Value,
) -> Result<Value, EvaluationError> {
    let event_digest = digest(&raw["event"]);
    let context = digest(&json!([pin, raw]));
    let Query {
        snapshot: s,
        event: e,
        sight,
        grant,
    } = serde_json::from_value(raw).map_err(|_| InvalidRequest)?;
    if !available(&s, &e) || s.open_event_digest != event_digest {
        return Ok(hold("reaction unavailable"));
    }
    let action = text(&grant["action"])?;
    let route = routes
        .as_array()
        .ok_or(InvalidArtifact)?
        .iter()
        .find(|r| r["id"] == action)
        .ok_or(InvalidRequest)?;
    let spec = &route["steps"][0];
    if spec["op"] != "reaction_eligibility"
        || spec["timing"] != "immediately_after_trigger"
        || spec["refresh"] != "start_of_own_turn"
    {
        return Err(InvalidArtifact);
    }
    let term = &spec["event"];
    if !e.trigger.matches(text(&term["kind"])?) {
        return Ok(hold("trigger mismatch"));
    }
    let actor = text(&term["reactor"])?;
    if actor != "either" && e.trigger.participant(actor)? != s.actor {
        return Ok(hold("wrong participant"));
    }
    let subject = e.trigger.participant(text(&term["visible_creature"])?)?;
    if subject.trim().is_empty() || !s.creatures.contains(subject) {
        return Ok(hold("unknown creature"));
    }
    if !(term["self_alternative"] == true && subject == s.actor) {
        let Some(fact) = sight else {
            return Ok(hold("check sight and distance"));
        };
        if fact.creature != subject
            || !fact.visible
            || u64::from(fact.distance_feet) > number(&term["range_feet"])?
        {
            return Ok(hold("check sight and distance"));
        }
    }
    if grant["actor"] != s.actor
        || grant["usage"] != "spell_slots"
        || grant["level"] != spec["level"]
    {
        return Err(InvalidRequest);
    }
    let state = json!({"turn_spends":u8::from(s.last_slot>=s.turn_start),
                     "remaining":s.remaining,"authorized_pools":s.authorized_pools});
    let options = funded_slots(&grant, &state, spec)?;
    if options.is_empty() {
        return Ok(hold("slot unavailable"));
    }
    Ok(
        json!({"status":"eligible","event":e.id,"actor":s.actor,"participant":subject,
              "action":action,"levels":options.iter().map(|v|&v["level"]).collect::<Vec<_>>(),
              "context":context}),
    )
}
