use super::*;
pub(super) fn apply(
    s: &mut Origin,
    e: &Value,
    a: &mut Value,
    spent: &mut query::Spent,
) -> Result<Value> {
    let t = &s.terms["creation"];
    if e["kind"] == "entity_recast" {
        check(t["recast"] == true)?;
        s.live = false;
        return Ok(json!({"removed":true}));
    }
    let distance = num(&e["feet"])?;
    if e["kind"] == "follow" {
        let r = &t["carrier"];
        let weight = num(&e["load"])?;
        let follow = distance > num(&r["follow"])?
            && flag(&e["clear"])?
            && num(&e["elevation"])? < num(&r["stop"])?;
        if weight > num(&r["capacity"])? || distance > num(&r["limit"])? {
            s.live = false;
            return Ok(json!({"dropped":true}));
        }
        return Ok(json!({"follow":follow,"within":r["follow"]}));
    }
    let r = &t["task"];
    let task = key(&e["task"])?;
    let initial = flag(&e["initial"])?;
    if initial {
        check(
            r["initial"] == true
                && e["turn"] == a["created_turn"]
                && e["tick"] == a["created_at"]
                && spent.insert((s.id.into(), num(&e["turn"])?, "initial".into()))
                && e["move"] == 0,
        )?;
    } else {
        if r["initial"] == true {
            check(e["turn"] != a["created_turn"] && e["method"] == r["action"])?;
        }
        query::pay(e, s.caster, &r["cost"], spent)?;
    }
    check(num(&e["move"])? <= num(&r["move"])?)?;
    if distance > num(&r["distance"])? {
        s.live = false;
        return Ok(json!({"removed":true}));
    }
    if r["mental"] == true {
        check(e["simple"] == true && e["link"] == true && task != "attack")?;
        a["origin"]["order"] = json!(task);
    } else {
        check(
            list(&r["tasks"])?.contains(&e["task"])
                && !list(&r["denied"])?.contains(&e["task"])
                && num(&e["pounds"])? <= num(&r["capacity"])?,
        )?;
        if task == "open_door_or_container" {
            check(e["locked"] == false)?;
        }
        if task == "stow_or_retrieve" {
            check(e["open"] == true)?;
        }
    }
    Ok(json!({"task":task,"moved":e["move"]}))
}
