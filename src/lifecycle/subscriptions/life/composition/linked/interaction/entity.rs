//! Instantiate graph-owned profiles directly in the shared actor frame.
use super::*;
mod action;
mod task;

pub(super) fn bind(s: &mut Origin, x: &Value, actors: &mut Value) -> Result<()> {
    let Some(t) = s.terms.get("creation") else {
        return Ok(());
    };
    let mut ids = Set::new();
    let mut remains = Set::new();
    let rows = list(&x["create"])?;
    check(!rows.is_empty())?;
    let mut renewal = false;
    if t["mode"] == "remains" {
        renewal = flag(&x["renew"])?;
        let limit = num(if renewal { &t["renew"] } else { &t["create"] })?
            + num(&t["extra"])? * (s.level - num(&t["base"])?);
        check(rows.len() <= limit as usize)?;
        s.expiry = num(&x["start"])?
            .checked_add(num(&t["authority"])?)
            .ok_or(InvalidRequest)?;
    } else {
        check(rows.len() == 1)?;
    }
    let mut grant = json!({});
    for row in rows {
        let id = key(&row["id"])?;
        check(ids.insert(id) && num(&row["feet"])? <= num(&t["range"])?)?;
        let mut link = json!({"creator":s.caster,"source":s.id,"controller":s.caster,"until":s.expiry,"profile":hash(t),"present":true});
        if renewal {
            let actor = &mut actors[id];
            let before = &actor["origin"];
            check(
                before["creator"] == s.caster
                    && before["controller"] == s.caster
                    && before["profile"] == hash(t)
                    && before["present"] == true
                    && num(&before["until"])? > num(&x["start"])?
                    && num(&actor["state"]["hp"])? > 0
                    && actor["state"]["target"] == id
                    && actor["actor"]["dead"] != true
                    && t["forms"][key(&actor["form"])?].is_object()
                    && remains.insert(key(&before["remains"])?.to_owned())
                    && actor["revision"] == x["revision"],
            )?;
            link["remains"] = before["remains"].clone();
            link["order"] = before["order"].clone();
            actor["origin"] = link;
            continue;
        }
        check(actors.get(id).is_none())?;
        if t["visible_space"] == true {
            check(row["visible"] == true && row["unoccupied"] == true)?;
        }
        if t["ground"] == true {
            check(row["ground"] == true && row["unoccupied"] == true)?;
        }
        let mut actor = if t["forms"].is_object() {
            let name = if t["mode"] == "remains" {
                let origin = key(&row["remains"])?;
                check(
                    origin != id
                        && remains.insert(origin.to_owned())
                        && row["unused"] == true
                        && row["type"] == t["type"]
                        && list(&t["sizes"])?.contains(&row["size"]),
                )?;
                link["remains"] = json!(origin);
                key(&t["outcomes"][key(&row["kind"])?])?
            } else {
                let item = &x["focus_item"];
                check(
                    key(&item["id"]).is_ok()
                        && item["owner"] == s.caster
                        && item["revision"] == x["revision"]
                        && item["eligible"] == true
                        && num(&item["gp"])? >= num(&t["focus_gp"])?,
                )?;
                key(&row["form"])?
            };
            let f = &t["forms"][name];
            check(f.is_object())?;
            let mut a = f.clone();
            a["form"] = json!(name);
            a["type"] = f["creature_type"].clone();
            a["ally"] = json!(t["allied"] == true);
            if t["after_caster"] == true {
                let caster = &actors[s.caster];
                let init: i32 = unpack(&caster["initiative"])?;
                let pb = num(&caster["pb"])?;
                let attack: i32 = unpack(&caster["spell_attack"])?;
                let dc = num(x.get("dc").unwrap_or(&x["grant"]["dc"]))?;
                check(
                    pb > 0 && dc > 0 && list(&caster["languages"])?.iter().all(|v| key(v).is_ok()),
                )?;
                a["initiative"] = json!(init);
                a["after"] = json!(s.caster);
                a["pb"] = json!(pb);
                a["understands"] = caster["languages"].clone();
                a["ac"] = json!(num(&f["base_ac"])? + s.level);
                a["hp"] = json!(
                    num(&f["base_hp"])?
                        + (s.level - num(&f["base_slot"])?) * num(&f["hp_per_higher_slot"])?
                );
                a["level"] = json!(s.level);
                a["multi_count"] = json!(s.level / num(&f["multiple"])?);
                a["spell_attack"] = json!(attack);
                a["dc"] = json!(dc);
                for pick in ["share", "breath"] {
                    check(list(&f["shareable_resistances"])?.contains(&row[pick]))?;
                }
                a["burst"]["kind"] = row["breath"].clone();
                grant = json!({"source":s.id,"kind":"resistance","damage_type":row["share"]});
                a["resistances"] = f["shareable_resistances"].clone();
            } else {
                a["understands"] = json!(["Common", key(&row["language"])?]);
                check(row["language"] != "Common")?;
            }
            a
        } else {
            let mut a = json!({"type":"Object","actor":{"scope":"object"},"immunities":[]});
            if let Some(body) = t.get("object") {
                a["profile"] = body.clone();
                a["hp"] = body["hp"].clone();
                a["ac"] = body["ac"].clone();
            }
            if let Some(disk) = t.get("carrier") {
                a["carrier"] = disk.clone();
            }
            a
        };
        if let Some(hp) = actor.get("hp") {
            let health = num(hp)?;
            let mut defenses = vec![];
            for (name, kind) in [
                ("resistances", "resistance"),
                ("damage_immunity", "immunity"),
                ("vulnerability", "vulnerability"),
            ] {
                if let Some(types) = actor.get(name) {
                    for value in list(types)? {
                        defenses.push(json!({"source":s.id,"kind":kind,"damage_type":value}));
                    }
                }
            }
            actor["state"] = json!({"target":id,"hp":health,"maximum":health,"temporary":0,"defenses":defenses,"adjustments":[]});
            actor["actor"] = json!({"scope":"monster"});
            actor.as_object_mut().ok_or(InvalidArtifact)?.remove("hp");
        }
        actor["created_turn"] = x["turn"].clone();
        actor["created_at"] = x["start"].clone();
        actor["origin"] = link;
        actor["revision"] = x["revision"].clone();
        actors[id] = actor;
    }
    s.data["created"] = json!(ids);
    s.data["shared"] = grant;
    s.data["renewed"] = json!(renewal);
    Ok(())
}

// Control expiring never deletes a persistent body. A manifestation
// instead depends on the continued existence of its source.
pub(super) fn sync(sources: &Sources, actors: &mut Value) -> Result<()> {
    for s in sources.values().filter(|s| s.terms["creation"].is_object()) {
        let t = &s.terms["creation"];
        for who in list(&s.data["created"])? {
            let a = &mut actors[key(who)?];
            if a["origin"]["source"] != s.id {
                continue;
            }
            let persistent = t["mode"] == "remains";
            let alive = a["actor"]["dead"] != true && a["state"]["hp"] != 0;
            let present = persistent || (s.effective() && alive);
            a["origin"]["present"] = json!(present);
            a["origin"]["controller"] = if s.effective() && alive {
                json!(s.caster)
            } else {
                Value::Null
            };
            if !s.live || !alive {
                a["origin"]["order"] = Value::Null;
            }
        }
        if s.data["shared"]["source"].is_string() {
            let defenses = actors[s.caster]["state"]["defenses"]
                .as_array_mut()
                .ok_or(InvalidRequest)?;
            defenses.retain(|x| x["source"] != s.id);
            if s.effective() {
                defenses.push(s.data["shared"].clone());
            }
        }
    }
    Ok(())
}
pub(super) fn handles(e: &Value) -> bool {
    matches!(
        e["kind"].as_str(),
        Some(
            "command"
                | "entity_turn"
                | "task_complete"
                | "wound"
                | "entity_condition"
                | "task"
                | "follow"
                | "dismiss"
                | "entity_recast"
        )
    )
}
fn command(s: &Origin, e: &Value, actors: &mut Value, spent: &mut query::Spent) -> Result<Value> {
    let policy = &s.terms["creation"]["command"];
    let targets = list(&e["group"])?;
    let instruction = key(&e["intent"])?;
    check(!targets.is_empty() && s.effective() && e["actor"] == s.caster && policy.is_object())?;
    if let Some(cost) = policy.get("cost") {
        query::pay(e, s.caster, cost, spent)?;
    }
    let mut addressed = Set::new();
    for target in targets {
        let id = key(&target["id"])?;
        let a = &mut actors[id];
        check(
            a["origin"]["controller"] == s.caster
                && a["origin"]["profile"] == hash(&s.terms["creation"])
                && addressed.insert(id)
                && target.get("intent").is_none(),
        )?;
        if policy["medium"] == "verbal" {
            check(e["can_speak"] == true && target["hears"] == true)?;
        } else {
            check(target["link"] == true && num(&target["feet"])? <= num(&policy["distance"])?)?;
        }
        a["origin"]["order"] = json!(instruction);
    }
    Ok(json!({"ordered":addressed}))
}

pub(super) fn observe(
    sources: &mut Sources,
    e: &Value,
    actors: &mut Value,
    spent: &mut query::Spent,
    frame: Option<(&Life, &Policy)>,
) -> Result<Value> {
    let source = key(&e["source"])?;
    let s = &sources[source];
    let t = &s.terms["creation"];
    let kind = key(&e["kind"])?;
    let who = key(&e["actor"])?;
    if kind == "wound" {
        let (life, policy) = frame.ok_or(InvalidRequest)?;
        let target = key(&e["target"])?;
        let result = action::hurt(life, policy, actors, target, e)?;
        if let Some(id) = actors[target]["origin"]["source"]
            .as_str()
            .filter(|_| actors[target]["state"]["hp"] == 0)
        {
            let o = sources.get_mut(id).ok_or(InvalidRequest)?;
            if o.terms["creation"]["zero_ends"] == true {
                o.live = false;
            }
        }
        return Ok(result);
    }
    check(t.is_object())?;
    if kind == "command" {
        return command(s, e, actors, spent);
    }
    let id = key(&e["entity"])?;
    let a = &actors[id];
    check(
        a["origin"]["source"] == source
            && a["origin"]["present"] == true
            && a["actor"]["dead"] != true,
    )?;
    match kind {
        "task" | "follow" | "entity_recast" => {
            check(s.effective() && who == s.caster)?;
            task::apply(
                sources.get_mut(source).ok_or(InvalidRequest)?,
                e,
                &mut actors[id],
                spent,
            )
        }
        "entity_condition" => {
            let label = key(&e["condition"])?;
            let immune = list(&a["immunities"])?.contains(&e["condition"]);
            if !immune {
                let a = &mut actors[id];
                if a.get("conditions").is_none() {
                    a["conditions"] = json!({});
                }
                a["conditions"][key(&e["effect"])?] = json!(label);
            }
            Ok(json!({"immune":immune}))
        }
        "task_complete" => {
            check(who == id && a["origin"]["order"].is_string())?;
            actors[id]["origin"]["order"] = Value::Null;
            Ok(json!({"idle":true}))
        }
        "entity_turn" => {
            check(who == id && e["owner"] == who && t["command"].is_object())?;
            if a["after"].is_string() {
                check(e["previous"] == a["after"])?;
            }
            check(spent.insert((who.into(), num(&e["turn"])?, "decision".into())))?;
            if !s.effective() {
                return Ok(json!({"free":true}));
            }
            if a["origin"]["order"].is_null() {
                check(e.get("activity").is_none())?;
                return Ok(
                    json!({"default":t["command"]["idle"],"movement":t["command"]["movement"]}),
                );
            }
            let mut result = json!({"order":a["origin"]["order"]});
            if e.get("activity").is_some() {
                let (life, policy) = frame.ok_or(InvalidRequest)?;
                result["action"] = action::execute(life, policy, sources, actors, e, spent)?;
            }
            if t["command"]["persistent"] == false {
                actors[id]["origin"]["order"] = Value::Null;
            }
            Ok(result)
        }
        "dismiss" => {
            check(who == s.caster && t["mode"] == "manifest" && s.data["focus"] == true)?;
            sources.get_mut(source).ok_or(InvalidRequest)?.live = false;
            Ok(json!({"dismissed":true}))
        }
        _ => Err(InvalidRequest),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn authority_and_existence_have_separate_clocks() {
        let t = json!({"creation":{"mode":"remains"}});
        let mut a = json!({"pet":{"origin":{"source":"cast","order":"patrol"},"state":{"hp":9}}});
        let mut all = Sources::from([(
            "cast",
            Origin {
                id: "cast",
                caster: "c",
                terms: &t,
                expiry: 1,
                level: 3,
                live: false,
                muted: Set::new(),
                learned: Set::new(),
                link_blocks: Set::new(),
                permanent: false,
                data: json!({"created":["pet"]}),
            },
        )]);
        sync(&all, &mut a).unwrap();
        assert_eq!(a["pet"]["origin"]["present"], true);
        assert!(a["pet"]["origin"]["controller"].is_null());
        assert!(a["pet"]["origin"]["order"].is_null());
        all.get_mut("cast").unwrap().live = true;
        sync(&all, &mut a).unwrap();
        assert_eq!(a["pet"]["origin"]["controller"], "c");
        assert_eq!(a["pet"]["state"]["hp"], 9);
    }
}
