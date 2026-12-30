//! The host supplies active instances only. Resolve each action against the
//! admitted artifacts. Rebuild the unspent set on every private replay.
use super::*;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Active {
    id: String,
    target: String,
    action: String,
    program: String,
}

pub(crate) struct Modifier {
    id: String,
    target: String,
    incoming: bool,
    advantage: bool,
}

pub(in super::super) fn valid_roll(term: &Value, incoming: bool) -> bool {
    let (role, mode, until) = if incoming {
        ("defender", "advantage", "end_of_casters_next_turn")
    } else {
        ("attacker", "disadvantage", "end_of_recipients_next_turn")
    };
    term == &json!({"kind":"next_attack","role":role,"mode":mode,"until":until})
}

pub(super) fn pending(
    attacks: &Attacks,
    factory: Option<&crate::action_factory::SaveFactory>,
    review: &Value,
    snap: &Snapshot,
) -> Result<Vec<Modifier>> {
    let Some(items) = review.get("next_attacks") else {
        return Ok(vec![]);
    };
    let active: Vec<Active> = decode(items)?;
    let mut ids = Set::new();
    let mut result = Vec::new();
    for item in active {
        if item.id.trim().is_empty()
            || !ids.insert(item.id.clone())
            || !snap.actors.contains_key(&item.target)
        {
            return Err(InvalidRequest);
        }
        let incoming = attacks.artifact["decision"]["routes"]
            .as_array()
            .ok_or(InvalidArtifact)?
            .iter()
            .find(|r| r["id"] == item.action)
            .and_then(|r| r["steps"][0].get("on_hit"));
        let outgoing = factory.and_then(|f| f.failed_roll(&item.action));
        let (term, against) = match (incoming, outgoing) {
            (Some(term), None) => (term, true),
            (None, Some(term)) => (term, false),
            _ => return Err(InvalidRequest),
        };
        if !valid_roll(term, against) || hash(term) != item.program {
            return Err(InvalidRequest);
        }
        result.push(Modifier {
            id: item.id,
            target: item.target,
            incoming: against,
            advantage: against,
        });
    }
    Ok(result)
}

// All eligible instances see the same roll, including opposed sources.
// Spending is exposed only on a completed proposal, never on a question.
pub(crate) fn apply(
    active: &mut Vec<Modifier>,
    actor: &str,
    target: &str,
    flags: &mut (bool, bool),
) -> Set<String> {
    let mut spent = Set::new();
    active.retain(|m| {
        if m.target != if m.incoming { target } else { actor } {
            return true;
        }
        if m.advantage {
            flags.0 = true
        } else {
            flags.1 = true
        }
        spent.insert(m.id.clone());
        false
    });
    spent
}

#[cfg(feature = "controls")]
pub(crate) fn instance(id: &str, target: &str, term: &Value) -> Result<Modifier> {
    let incoming = term["role"] == "defender";
    if !valid_roll(term, incoming) {
        return Err(InvalidArtifact);
    }
    Ok(Modifier {
        id: id.into(),
        target: target.into(),
        advantage: incoming,
        incoming,
    })
}

// Host-verified situational advantage has the same authority as eligible
// flags, but a single qualifying roll consumes it (even on cancellation).
pub(super) fn contextual(
    active: &mut Vec<Modifier>,
    raw: &Value,
    caster: &str,
    snap: &Snapshot,
) -> Result<()> {
    let mut seen: Set<_> = active.iter().map(|m| m.id.clone()).collect();
    for (id, who) in raw.as_object().ok_or(InvalidRequest)? {
        // A host-proven outgoing penalty applies to the first attack only,
        // even if the action asks for several independently targeted rolls.
        let (target, advantage): (String, bool) = if who.is_object() {
            if who != &serde_json::json!({"outgoing":caster,"mode":"disadvantage"}) {
                return Err(InvalidRequest);
            }
            (caster.to_owned(), false)
        } else {
            (decode(who)?, true)
        };
        if id.trim().is_empty() || !seen.insert(id.clone()) || !snap.actors.contains_key(&target) {
            return Err(InvalidRequest);
        }
        active.push(Modifier {
            id: id.clone(),
            incoming: target != caster,
            target,
            advantage,
        });
    }
    Ok(())
}

#[test]
fn first_qualifying_roll_only() {
    let make = |id: &str, target: &str, incoming| Modifier {
        id: id.into(),
        target: target.into(),
        incoming,
        advantage: true,
    };
    let mut m = vec![make("actor", "a", false), make("ally", "b", true)];
    let mut flags = (false, true);
    assert_eq!(
        apply(&mut m, "a", "c", &mut flags),
        Set::from(["actor".into()])
    );
    assert_eq!(flags, (true, true));
    let mut flags = (false, false);
    assert_eq!(
        apply(&mut m, "a", "b", &mut flags),
        Set::from(["ally".into()])
    );
    assert!(flags.0);
    let mut flags = (false, false);
    assert!(apply(&mut m, "a", "b", &mut flags).is_empty());
    assert_eq!(flags, (false, false));
}
