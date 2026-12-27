//! Per-source clock counters come from the host turn ledger. Refresh at
//! each observation and consume each applicable next-roll contribution.
use super::*;

pub(super) fn consume(
    l: &mut Value,
    who: &str,
    target: &str,
    obs: &mut Value,
    q: &Value,
) -> Result<()> {
    let mut keep = vec![];
    let mut slow = json!({});
    for row in list(&l["effects"])? {
        let owner = key(&row["source"])?;
        let subject = key(&row["target"])?;
        let clock = &q["clock"][owner];
        let start = num(&clock["start"])?;
        let end = num(&clock["end"])?;
        let initial = num(&row["start"])?;
        check(start >= initial && end <= start)?;
        let active = match key(&row["expiry"])? {
            "start_of_attackers_next_turn" => start == initial,
            "end_of_attackers_next_turn" => end <= initial,
            _ => return Err(InvalidRequest),
        };
        if !active {
            continue;
        }
        match key(&row["mode"])? {
            "advantage" if owner == who && subject == target => {
                obs["advantage"] = json!(true);
                continue;
            }
            "disadvantage" if subject == who => {
                obs["disadvantage"] = json!(true);
                continue;
            }
            "slow" => {
                slow[subject] =
                    json!(num(&row["feet"])?.max(slow[subject].as_u64().unwrap_or(0) as u32));
            }
            "advantage" | "disadvantage" => (),
            _ => return Err(InvalidRequest),
        }
        keep.push(row.clone());
    }
    l["effects"] = json!(keep);
    l["speed_reduction"] = slow;
    Ok(())
}

pub(super) fn apply(
    rule: &Value,
    q: &Value,
    h: &Value,
    l: &mut Value,
    out: &mut Value,
) -> Result<()> {
    let who = key(&q["recipient"])?;
    let target = key(&h["target"])?;
    let landed = out.get("impact").is_some();
    if h.get("push").is_some() {
        check(rule["direction"] == "straight_away" && landed)?;
    }
    if rule.is_null() {
        return Ok(());
    }
    if rule["requires_light_extra_attack"] == true {
        check(q["owner"] == who && (h.get("extra").is_none() || h["extra"] == "light"))?;
        return Ok(());
    }
    check(q["actors"][target]["actor"]["scope"] != "object")?;
    if !landed {
        return Ok(());
    }
    if rule["require_melee_hit"] == true {
        check(h["mode"] == "melee")?;
        if l["split_used"][who] != q["turn"] {
            l["split"][who] = json!({"slot":h["weapon"],"target":target,"event":q["event"],"turn":q["turn"],"feet":rule["second_from_first_feet"]});
        }
        return Ok(());
    }
    if rule["direction"] == "straight_away" {
        let feet = num(&h["push"])?;
        check(
            feet <= num(&rule["max_feet"])?
                && list(&rule["target_sizes"])?.contains(&q["targets"][target]["size"])
                && feet <= num(&q["targets"][target]["clear_feet"])?,
        )?;
        out["move"] = json!({"from":who,"target":target,"direction":rule["direction"],"feet":feet});
        return Ok(());
    }
    let damage = out["impact"]["allocation"]["taken"].as_u64().unwrap_or(0) > 0;
    if (rule["damage_required"] == true || rule["requires_damage"] == true) && !damage {
        return Ok(());
    }
    let start = num(&q["clock"][who]["start"])?;
    let mut row =
        json!({"source":who,"target":target,"start":start,"expiry":key(&rule["expiry"])?});
    if let Some(reduction) = rule.get("feet_per_effect") {
        row["mode"] = json!("slow");
        let feet = num(reduction)?.min(num(&rule["max_reduction_feet"])?);
        row["feet"] = json!(feet);
        l["speed_reduction"][target] = json!(feet);
    } else {
        check(
            rule["maximum_rolls"] == 1
                && ((rule["mode"] == "advantage"
                    && rule["roll_actor"] == "attacker"
                    && rule["roll_target"] == "original_target")
                    || (rule["mode"] == "disadvantage"
                        && rule["roll_actor"] == "target"
                        && rule["roll_target"] == "any")),
        )?;
        row["mode"] = rule["mode"].clone();
    }
    let list = l["effects"].as_array_mut().ok_or(InvalidRequest)?;
    list.retain(|v| !(v["source"] == who && v["target"] == target && v["mode"] == row["mode"]));
    list.push(row);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contribution_belongs_to_a_pair_until_next_end() {
        let mut ledger = json!({"effects":[{"mode":"advantage","source":"a","target":"b","start":2,"expiry":"end_of_attackers_next_turn"}]});
        let q = json!({"clock":{"a":{"start":3,"end":2}}});
        let mut obs = json!({});
        consume(&mut ledger, "a", "c", &mut obs, &q).unwrap();
        assert!(obs["advantage"].is_null());
        let mut expired = ledger.clone();
        consume(
            &mut expired,
            "a",
            "b",
            &mut obs,
            &json!({"clock":{"a":{"start":3,"end":3}}}),
        )
        .unwrap();
        assert!(obs["advantage"].is_null());
        consume(&mut ledger, "a", "b", &mut obs, &q).unwrap();
        assert_eq!(obs["advantage"], true);
        assert_eq!(ledger["effects"], json!([]));
    }
}
