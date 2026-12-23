//! Prepare a single future event without freezing HP, defenses or concentration.
use super::*;

pub(super) enum Trigger {
    Hit { critical: bool },
    FailedSave,
}

pub(super) fn arm(
    term: &Value,
    level: &damage::Level,
    trigger: Trigger,
    cast: &str,
    caster: &str,
    target: &str,
    action: &Value,
) -> Result<Value> {
    let damage::Level::Slot(slot) = level else {
        return Err(InvalidRequest);
    };
    let (expected, critical) = match trigger {
        Trigger::Hit { critical } if term["critical"] == "ask_damage_dice_scope" => {
            ("hit", critical)
        }
        Trigger::FailedSave if term.get("critical").is_none() => ("failed_save", false),
        _ => return Err(InvalidArtifact),
    };
    if term["trigger"] != expected || term["when"] != "end_target_next_turn" {
        return Err(InvalidArtifact);
    }
    let growth: damage::Growth = decode(&term["growth"])?;
    let count = growth.quantity(decode(&term["base"])?, level)?;
    let program = hash(term);
    let id = hash(&json!([
        cast, caster, target, action, slot, program, critical
    ]));
    Ok(
        json!({"id":id,"cast":cast,"source":caster,"target":target,"action":action,
        "slot":slot,"program":program,"critical":critical,"count":count,
        "sides":term["sides"],"damage_type":term["damage_type"],"when":term["when"]}),
    )
}
