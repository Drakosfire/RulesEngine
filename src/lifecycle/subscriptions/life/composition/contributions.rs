//! Independent consumers of a single cast. The host supplies facts, never effects.
//! The candidate lives on this stack until *all* recipients and events succeed.
use super::*;
use crate::action_factory::temporary::replacement;
use applicability::interactions::roll_mode;
mod observe;

fn flag(v: &Value) -> Result<bool> {
    v.as_bool().ok_or(InvalidRequest)
}

fn contains(v: &Value, id: &str) -> Result<bool> {
    Ok(list(v)?.iter().any(|x| x == id))
}

fn selection(p: &Value, q: &Value, entry: &Value) -> Result<Value> {
    let target = key(&q["target"])?;
    let caster = key(&q["caster"])?;
    let criteria = &entry["subject"];
    let rows = list(&q["selected"])?;
    check(!rows.is_empty() && rows.len() <= capacity(p, q)? as usize)?;
    let mut selected = json!({});
    for row in rows {
        let who = key(&row["actor"])?;
        let actor = &q["actors"][who];
        check(
            selected.get(who).is_none()
                && actor["state"]["target"] == who
                && actor["dead"] == false,
        )?;
        if let Some(kind) = criteria.get("creature") {
            check(key(&actor["type"]).is_ok() && (kind == "Creature" || kind == &actor["type"]))?;
        }
        if criteria["kind"] == "caster" {
            check(who == caster)?;
        } else if p["feet"].is_null() {
            check(row["touch"] == true)?;
        } else {
            check(num(&row["distance"])? <= num(&p["feet"])?)?;
        }
        check(
            (criteria["willing"] == false || row["willing"] == true)
                && (criteria["visible"] == false || row["visible"] == true),
        )?;
        selected[who] = row.clone();
    }
    check(selected.get(target).is_some())?;
    Ok(selected)
}

// The answer supplies d20 faces and an actor modifier. Derive mode and result.
pub(super) fn contest(roll: &Value, adv: bool, dis: bool, extra: u32) -> Result<Value> {
    let positive = flag(&roll["advantage"])?;
    let negative = flag(&roll["disadvantage"])?;
    let mode = roll_mode(adv || positive, dis || negative, "normal");
    let faces = list(&roll["faces"])?;
    check(faces.len() == if mode == "normal" { 1 } else { 2 })?;
    let mut face = num(&faces[0])?;
    for f in faces {
        let n = num(f)?;
        check((1..=20).contains(&n))?;
        face = if mode == "advantage" {
            face.max(n)
        } else {
            face.min(n)
        };
    }
    let modifier: i32 = unpack(&roll["modifier"])?;
    let total = i64::from(face) + i64::from(extra) + i64::from(modifier);
    Ok(json!({"mode":mode,"face":face,"extra":extra,"total":total}))
}

fn pass(entry: &Value, q: &Value, row: &Value) -> Result<Value> {
    let Some(ability) = entry.get("ability") else {
        check(row.get("save").is_none())?;
        return Ok(Value::Null);
    };
    let dc = num(&q["grant"]["dc"])?;
    let roll = &row["save"];
    let adv = flag(&entry["advantage_if_fighting"])? && flag(&row["fighting_caster_side"])?;
    check(dc > 0 && roll.get("bonus").is_none())?;
    let mut receipt = contest(roll, adv, false, 0)?;
    receipt["passed"] = json!(saved(
        &roll["ability"],
        ability,
        receipt["total"].as_i64().ok_or(InvalidRequest)?,
        dc
    )?);
    Ok(receipt)
}

fn choices(spec: &Value, row: &Value) -> Result<Value> {
    let mut out = json!({});
    if let Some(menu) = spec.get("choices") {
        for (field, items) in menu.as_object().ok_or(InvalidArtifact)? {
            let choice = key(&row["choices"][field])?;
            check(contains(items, choice)?)?;
            out[field] = json!(choice);
        }
        check(row["choices"] == out)?;
    } else {
        check(row.get("choices").is_none())?;
    }
    Ok(out)
}

struct Cast<'a> {
    caster: &'a str,
    source: &'a str,
    spec: &'a Value,
    q: &'a Value,
    policy: &'a Policy,
    actors: Value,
    grants: Value,
    active: Set<String>,
    aware: Set<String>,
}

impl Cast<'_> {
    fn release(&mut self, who: &str) {
        if self.active.remove(who) && self.spec["awareness"] == true {
            self.aware.insert(who.into());
        }
    }
    fn clear(&mut self) {
        for who in self.active.clone() {
            self.release(&who);
        }
    }
    fn install(&mut self, entry: &Value, who: &str, row: &Value) -> Result<()> {
        let chosen = choices(self.spec, row)?;
        let save = pass(entry, self.q, row)?;
        let subject = &mut self.actors[who];
        let mut conditions: Set<String> = unpack(&subject["conditions"])?;
        let label = self.spec["condition"].get("label");
        let immune = if let Some(label) = label {
            contains(&subject["immunities"], key(label)?)?
        } else {
            false
        };
        let active = save["passed"] != true && !immune;
        let mut removed = vec![];
        let mut resistance = vec![];
        if active {
            self.active.insert(who.into());
            if let Some(clear) = self.spec.get("remove") {
                for condition in list(clear)? {
                    if conditions.remove(key(condition)?) {
                        removed.push(condition.clone());
                    }
                }
                subject["conditions"] = json!(conditions);
            }
            if let Some(term) = self.spec.get("resistance") {
                resistance = if let Some(selector) = term.get("choice") {
                    vec![json!(key(&chosen[key(selector)?])?)]
                } else {
                    list(&term["types"])?.to_vec()
                };
            }
        }
        self.grants[who] = json!({"choices":chosen,"save":save,"immune":immune,"applied":active,
            "removed":removed,"resistance":resistance});
        Ok(())
    }
}

pub(super) fn resolve(policy: &Policy, p: &Value, q: &Value, branch: &Value) -> Result<Value> {
    actions::fields(branch, &["entry", "contributions"])?;
    let spec = &branch["contributions"];
    actions::fields(
        spec,
        &[
            "condition",
            "attitude",
            "awareness",
            "choices",
            "rolls",
            "remove",
            "immunity",
            "subscriptions",
            "resistance",
        ],
    )?;
    check(!spec.as_object().ok_or(InvalidArtifact)?.is_empty())?;
    let entry = &branch["entry"];
    check(
        (p["ports"].get("save").is_some() == entry["ability"].is_string())
            && entry["subject"]["kind"] == p["recipient"]
            && p["concentration"] == p["duration"]["concentration"],
    )?;
    let rows = selection(p, q, entry)?;
    let source = key(&q["cast"])?;
    let caster = key(&q["caster"])?;
    check(
        q["actors"][caster]["state"]["target"] == caster && q["actors"][caster]["dead"] == false,
    )?;
    let mut frame = Cast {
        caster,
        source,
        spec,
        q,
        policy,
        actors: q["actors"].clone(),
        grants: json!({}),
        active: Set::new(),
        aware: Set::new(),
    };
    for (who, row) in rows.as_object().ok_or(InvalidRequest)? {
        frame.install(entry, who, row)?;
    }
    let start = num(&q["start"])?;
    let expiry = start
        .checked_add(num(&p["duration"]["rounds"])?)
        .ok_or(InvalidRequest)?;
    let maintained = flag(&p["concentration"])?;
    let mut focus = q["concentration"].clone();
    check(focus.is_null() || key(&focus)? != source)?;
    let mut replaced = Value::Null;
    if maintained {
        replaced = focus;
        focus = json!(source);
    }
    let mut cursor = events::Cursor::new(start);
    let mut trace = vec![];
    let mut boundaries = Set::new();
    let stream = list(&q["events"])?;
    for e in stream {
        let tick = cursor.observe(e)?;
        if tick >= expiry {
            frame.clear();
        }
        let who = key(&e["actor"])?;
        let kind = key(&e["kind"])?;
        check(q["actors"][who]["state"]["target"] == who)?;
        if let Some(other) = e.get("target") {
            check(q["actors"][key(other)?]["state"]["target"] == *other)?;
        }
        if matches!(kind, "turn_start" | "turn_end") {
            check(boundaries.insert((tick, who, kind)))?;
        }
        let result = match kind {
            "concentration_end" => {
                if key(&e["cast"])? == source {
                    check(maintained && who == caster)?;
                    frame.clear();
                }
                Value::Null
            }
            "end_grant" => {
                if key(&e["cast"])? == source {
                    frame.release(who);
                }
                Value::Null
            }
            _ => frame.observe(e)?,
        };
        trace.push(json!({"id":e["id"],"result":result,"active":frame.active,"aware":frame.aware}));
    }
    if maintained && frame.active.is_empty() {
        focus = Value::Null;
    }
    let mut grants = json!({});
    for id in &frame.active {
        grants[id] = json!({"source":source,"caster":caster,"until":expiry,"choices":frame.grants[id]["choices"],
            "condition":spec["condition"]["label"],"attitude":spec["attitude"],"immunity":spec["immunity"],
            "resistance":frame.grants[id]["resistance"],"rolls":spec["rolls"],"subscriptions":spec["subscriptions"]});
    }
    Ok(
        json!({"source":source,"until":expiry,"initial":frame.grants,"grants":grants,
              "actors":frame.actors,"aware":frame.aware,"focus":focus,"replaced":replaced,"trace":trace}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contest_cancels_opposed_modes_and_counts_the_faces() {
        let mut roll = json!({"advantage":false,"disadvantage":true,"faces":[6],"modifier":-2});
        assert_eq!(contest(&roll, true, false, 3).unwrap()["total"], 7);
        assert!(contest(&roll, false, false, 3).is_err());
        roll["faces"] = json!([8, 3]);
        assert_eq!(contest(&roll, false, false, 0).unwrap()["face"], 3);
        roll["faces"] = json!([1, 21]);
        assert!(contest(&roll, false, false, 0).is_err());
    }

    #[test]
    fn choice_is_closed_per_recipient() {
        let term = json!({"choices":{"aspect":["x","y"]}});
        for value in [
            json!({}),
            json!({"aspect":"z"}),
            json!({"aspect":"x","extra":"y"}),
        ] {
            assert!(choices(&term, &json!({"choices":value})).is_err());
        }
        assert_eq!(
            choices(&term, &json!({"choices":{"aspect":"y"}})).unwrap()["aspect"],
            "y"
        );
    }

    #[test]
    fn no_free_target_and_no_repeated_subject() {
        let p = json!({"feet":10,"capacity":{"base_slot":1,"base_targets":1,"extra_targets_per_slot":1}});
        let mut q = json!({"slot":2,"target":"x","caster":"c","actors":{"x":{"state":{"target":"x"},"dead":false,"type":"X"}},
                         "selected":[{"actor":"x","distance":10,"visible":true}]});
        let entry =
            json!({"subject":{"kind":"selected","visible":true,"willing":false,"creature":"X"}});
        assert!(selection(&p, &q, &entry).is_ok());
        q["selected"][0]["distance"] = json!(11);
        assert!(selection(&p, &q, &entry).is_err());
        q["selected"][0]["distance"] = json!(9);
        let row = q["selected"][0].clone();
        q["selected"].as_array_mut().unwrap().push(row);
        assert!(selection(&p, &q, &entry).is_err());
    }

    #[test]
    fn material_cost_must_have_current_owner_and_value() {
        let p =
            json!({"level":1,"turn_limit":1,"price":1,"material":{"consume":true,"minimum_gp":25}});
        let mut q = json!({"caster":"c","slot":1,"eligible":true,"revision":4,"expected":4,
            "grant":{"actor":"c","action":"a","level":1,"usage":"spell_slots","pools":{"1":1}},
            "ledger":{"authorized_pools":["1"],"turn_spends":0,"remaining":{"1":1}},
            "material":{"id":"stock","gp":25,"eligible":true,"revision":4,"owner":"c"}});
        assert_eq!(payment("p", "a", &p, &q).unwrap()["consume"], "stock");
        for (field, value) in [
            ("gp", json!(24)),
            ("revision", json!(3)),
            ("owner", json!("b")),
            ("eligible", json!(false)),
        ] {
            let mut bad = q.clone();
            bad["material"][field] = value;
            assert!(payment("p", "a", &p, &bad).is_err());
        }
        q["material"] = Value::Null;
        assert!(payment("p", "a", &p, &q).is_err());
    }
}
