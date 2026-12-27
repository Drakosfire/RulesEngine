//! An observer learns about one source. None of these operations writes a host fact.
use super::*;

fn channels(presentation: &Value, allowed: &Value) -> Result<()> {
    let entries = presentation.as_object().ok_or(InvalidRequest)?;
    check(!entries.is_empty())?;
    for (name, value) in entries {
        check(list(allowed)?.contains(&json!(name)))?;
        key(value)?;
    }
    Ok(())
}

pub(super) fn bind(o: &mut Origin, q: &Value, actors: &Value) -> Result<()> {
    if let Some(rule) = o.terms.get("report") {
        let overlay = &q["overlay"];
        let target = key(&overlay["id"])?;
        check(overlay["touch"] == true)?;
        let days = num(&overlay["consecutive_same_target_days"])?;
        check(days > 0)?;
        o.permanent = days >= num(&rule["renew"])?;
        let mut property = json!({"subject":target});
        match key(&overlay["kind"])? {
            "creature" => {
                check(
                    actors[target].is_object()
                        && overlay["willing"] == true
                        && key(&actors[target]["type"])? != key(&overlay["mask"])?,
                )?;
                property["mask"] = overlay["mask"].clone();
            }
            "object" => {
                check(
                    overlay["worn"] == false
                        && overlay["carried"] == false
                        && list(&rule["choices"])?.contains(&overlay["choice"]),
                )?;
                let choice = key(&overlay["choice"])?;
                if let Some(status) = rule["eligibility"].get(choice) {
                    check(status == &overlay["status"])?;
                }
                match choice {
                    "appears_magical" => property["magical"] = json!(true),
                    "appears_nonmagical" => property["magical"] = json!(false),
                    "appears_chosen_school" => property["school"] = json!(key(&overlay["school"])?),
                    _ => return Err(InvalidRequest),
                }
            }
            _ => return Err(InvalidRequest),
        }
        o.data = property;
    }
    let Some(r) = o.terms.get("appearance") else {
        return Ok(());
    };
    let f = &q["figure"];
    let subject = key(&f["subject"])?;
    let dc = num(&q["grant"]["dc"])?;
    check(dc > 0 && num(&f["feet"])? <= num(&r["range"])?)?;
    let mut available = r["channels"].clone();
    if let Some(modes) = r.get("modes") {
        check(list(modes)?.contains(&f["mode"]))?;
        available = if f["mode"] == "sound" {
            check(list(&r["patterns"])?.contains(&f["pattern"]) && f["within_volume"] == true)?;
            json!(["sound"])
        } else {
            json!(["sight"])
        };
    }
    channels(&f["presentation"], &available)?;
    match key(&r["subject"])? {
        "projection" => {
            if f["mode"] != "sound" || r.get("modes").is_none() {
                check(
                    f["presentation"]["sight"].is_string()
                        && (1..=num(&r["side"])?).contains(&num(&f["side"])?)
                        && list(&r["depictions"])?.contains(&f["depicts"]),
                )?;
            }
            if r["visible"] == true {
                check(f["visible"] == true)?;
            }
        }
        "self" => check(
            subject == o.caster
                && f["same_limbs"] == true
                && num(&f["height_delta"])? <= num(&r["height"])?,
        )?,
        "terrain" => check(f["natural"] == true && f["side"] == r["fixed"])?,
        _ => return Err(InvalidArtifact),
    }
    if let Some(tier) = r.get("permanent_at") {
        o.permanent = o.level >= num(tier)?;
    }
    o.data = json!({"subject":subject,"presentation":f["presentation"],"dc":dc,"position":f["feet"],"pattern":f["pattern"],"permanent":o.permanent,"focus":flag(&r["focus"])? && !o.permanent});
    Ok(())
}

pub(super) fn masked<'a>(sources: &'a Sources, id: &str) -> Result<Option<&'a str>> {
    let mut result = None;
    for s in sources
        .values()
        .filter(|s| s.effective() && s.data["subject"] == id && s.data.get("mask").is_some())
    {
        let v = key(&s.data["mask"])?;
        check(result.is_none_or(|old| old == v))?;
        result = Some(v);
    }
    Ok(result)
}

pub(super) fn reported(
    sources: &Sources,
    item: &Value,
    q: &Value,
    observer: &str,
) -> Result<Value> {
    let mut result = item.clone();
    let subject = key(&item["id"])?;
    if q.get("categories").is_some() {
        if let Some(ty) = masked(sources, subject)? {
            result["category"] = json!(ty);
        }
    }
    let mut claims = BTreeMap::new();
    for s in sources
        .values()
        .filter(|s| s.effective() && s.data["subject"] == subject)
    {
        if q["property"] == "magical" && s.terms.get("report").is_some() {
            for attr in ["magical", "school"] {
                if let Some(v) = s.data.get(attr) {
                    check(claims.insert(attr, v).is_none_or(|old| old == v))?;
                }
            }
        }
        if (q["sensor"] == true || q.get("ethereal").is_some())
            && !s.learned.contains(observer)
            && s.terms["appearance"]["subject"] == "self"
        {
            let v = &s.data["presentation"]["sight"];
            check(claims.insert("appearance", v).is_none_or(|old| old == v))?;
        }
    }
    for (k, v) in claims {
        result[k] = v.clone();
        if k == "school" {
            result["spell"] = json!(true);
            result["magical"] = json!(true);
        }
    }
    Ok(result)
}

pub(super) fn observe(
    sources: &mut Sources,
    e: &Value,
    actors: &Value,
    spent: &mut query::Spent,
) -> Result<Value> {
    let src = key(&e["source"])?;
    let who = key(&e["actor"])?;
    let event = key(&e["kind"])?;
    let channel = key(&e["channel"])?;
    check(
        actors[who].is_object()
            && matches!(
                channel,
                "sight" | "sound" | "smell" | "temperature" | "touch"
            ),
    )?;
    let path_channel = if event == "contact" || channel == "touch" {
        "physical"
    } else {
        channel
    };
    let blocked = !boundary::denied(sources, e, actors, path_channel, None)?.is_empty();
    let s = sources.get_mut(src).ok_or(InvalidRequest)?;
    let r = &s.terms["appearance"];
    check(r.is_object() && e["subject"] == s.data["subject"])?;
    let active = s.effective();
    let available = s.data["presentation"].get(channel).is_some();
    if event == "perceive" {
        let true_sight = flag(&e["true_sight"])? && channel == "sight";
        let can = flag(&e["can_sense"])? && !blocked;
        if !can {
            return Ok(json!({"view":null}));
        }
        let actual = &e["actual"];
        check(e.get("actual").is_some() && (actual.is_null() || actual.is_string()))?;
        if !active
            || !available
            || true_sight
            || (r["subject"] == "terrain" && e["object"] != "natural")
        {
            return Ok(json!({"view":actual}));
        }
        let perceived = &s.data["presentation"][channel];
        if !s.learned.contains(who) {
            return Ok(json!({"view":perceived}));
        }
        let mode = if channel != "sight" && r.get("other_discovered").is_some() {
            &r["other_discovered"]
        } else {
            &r["discovered"]
        };
        return match key(mode)? {
            "see_through" => Ok(json!({"view":actual,"through":true})),
            "faint_to_observer" => Ok(json!({"view":perceived,"faint":true})),
            "aware" => Ok(json!({"view":perceived,"disguise":true})),
            "vague_image_over_real_terrain" => Ok(json!({"view":actual,"overlay":perceived})),
            _ => Err(InvalidArtifact),
        };
    }
    check(active && !blocked)?;
    match event {
        "study" => {
            check(available && e["can_sense"] == true && e["skill"] == r["study"]["check"])?;
            query::pay(e, who, &r["study"]["action"], spent)?;
            let total = contributions::contest(&e["roll"], false, false, 0)?["total"]
                .as_i64()
                .ok_or(InvalidRequest)?;
            if total >= i64::from(num(&s.data["dc"])?) {
                s.learned.insert(who.into());
            }
        }
        "contact" => {
            check(channel == "touch" && s.data["presentation"]["sight"].is_string())?;
            match key(&r["contact"])? {
                "passes" => {
                    s.learned.insert(who.into());
                }
                "obvious" => {
                    if flag(&e["obvious"])? {
                        s.learned.insert(who.into());
                    }
                }
                "mismatch" => return Ok(json!({"mismatch":true})),
                _ => return Err(InvalidArtifact),
            }
        }
        "move_image" => {
            check(
                who == s.caster
                    && r.get("move").is_some()
                    && num(&e["feet"])? <= num(&r["range"])?
                    && channel == "sight",
            )?;
            if r["nearby"] == true {
                check(num(&e["current_feet"])? <= num(&r["range"])?)?;
            }
            query::pay(e, who, &r["move"], spent)?;
            if let Some(next) = e.get("presentation") {
                channels(next, &r["channels"])?;
                check(next["sight"].is_string() && e["natural_movement"] == true)?;
                s.data["presentation"] = next.clone();
            }
            s.data["position"] = e["feet"].clone();
            return Ok(json!({"position":s.data["position"]}));
        }
        "sound" => {
            check(
                who == s.caster
                    && channel == "sound"
                    && available
                    && (s.data["pattern"] == "discrete" || r.get("other_discovered").is_some())
                    && e["within_volume"] == true,
            )?;
            s.data["presentation"]["sound"] = json!(key(&e["content"])?);
        }
        _ => return Err(InvalidRequest),
    }
    Ok(json!({"discerned":s.learned.contains(who)}))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn presentation_cannot_add_an_unreviewed_channel() {
        let allowed = json!(["sight"]);
        assert!(channels(&json!({"sight":"oak"}), &allowed).is_ok());
        for item in [
            json!({}),
            json!({"sight":"oak","sound":"rustle"}),
            json!({"sight":{"damage":4}}),
        ] {
            assert!(channels(&item, &allowed).is_err());
        }
    }
    #[test]
    fn observation_does_not_mutate_the_subject() {
        let mut o = Origin {
            id: "a",
            caster: "c",
            terms: &json!({"report":{}}),
            expiry: 8,
            level: 1,
            live: true,
            muted: Set::new(),
            learned: Set::new(),
            link_blocks: Set::new(),
            permanent: false,
            data: json!({"subject":"x","school":"Illusion"}),
        };
        let host = json!({"id":"x","school":"Evocation","magical":true});
        let q = json!({"property":"magical"});
        let mut sources = Sources::new();
        o.muted.insert("temp".to_string());
        sources.insert("a", o);
        assert_eq!(reported(&sources, &host, &q, "c").unwrap(), host);
        sources.get_mut("a").unwrap().muted.clear();
        assert_eq!(
            reported(&sources, &host, &q, "c").unwrap()["school"],
            "Illusion"
        );
        assert_eq!(host["school"], "Evocation");
    }
}
