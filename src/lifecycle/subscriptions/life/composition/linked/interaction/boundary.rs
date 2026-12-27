use super::*;

impl Origin<'_> {
    pub(super) fn place(&mut self, input: &Value, actors: &Value, base: u32) -> Result<()> {
        let b = &self.terms["boundary"];
        let at = &input["placement"];
        let range = num(&b["range"])?;
        check(num(&at["distance"])? <= range)?;
        self.data = json!({"position":at["distance"]});
        if let Some(shape) = b.get("partition") {
            let form = key(&at["form"])?;
            key(&at["orientation"])?;
            if form == "panels" {
                check(
                    at["panels"] == shape["panels"]
                        && at["side"] == shape["side_feet"]
                        && at["contiguous"] == true,
                )?;
            } else {
                check(
                    list(&shape["forms"])?.contains(&at["form"])
                        && (1..=num(&shape["max_radius"])?).contains(&num(&at["radius"])?),
                )?;
            }
            let mut push = BTreeMap::new();
            for cut in list(&at["intersections"])? {
                let who = key(&cut["actor"])?;
                let side = key(&cut["side"])?;
                check(
                    actors[who].is_object()
                        && matches!(side, "inside" | "outside")
                        && push.insert(who, side).is_none(),
                )?;
            }
            self.data = json!({"geometry":shape,"form":form,"displacement":push,"orientation":at["orientation"]});
        } else {
            self.data["radius"] = b["radius"].clone();
            self.data["follows"] = if flag(&b["mobile"])? {
                json!(self.caster)
            } else {
                Value::Null
            };
        }
        if b["fit"] == true {
            self.live = flag(&at["fits"])?;
            let mut inside = Set::new();
            for x in list(&at["occupants"])? {
                check(inside.insert(key(x)?))?;
            }
            check(inside.contains(self.caster))?;
            self.data["original"] = json!(inside);
            self.data["color"] = json!(key(&at["color"])?);
            self.data["climate"] = b["climate"].clone();
        }
        if !self.live {
            self.data = json!({"failed":"fit"});
            return Ok(());
        }
        for rule in list(&b["filters"])? {
            if let Some(value) = rule.get("ceiling") {
                let extra = num(&rule["growth"])?
                    .checked_mul(self.level.checked_sub(base).ok_or(InvalidRequest)?)
                    .ok_or(InvalidRequest)?;
                self.data["ceiling"] =
                    json!(num(value)?.checked_add(extra).ok_or(InvalidRequest)?);
            }
        }
        Ok(())
    }

    pub(super) fn boundary_change(&mut self, e: &Value) -> Result<Value> {
        let b = &self.terms["boundary"];
        check(b.is_object())?;
        match key(&e["kind"])? {
            "leave" | "recast" => {
                check(e["actor"] == self.caster && list(&b["ends"])?.contains(&e["kind"]))?;
                self.live = false;
            }
            "lighting" => {
                check(
                    self.effective()
                        && e["actor"] == self.caster
                        && list(&b["light"])?.contains(&e["mode"]),
                )?;
                self.data["light"] = e["mode"].clone();
            }
            "impact" => {
                check(self.effective())?;
                let force = &e["cause"];
                if list(&b["destroy"])?.contains(force) {
                    self.live = false;
                } else {
                    check(list(&b["immune"])?.contains(force))?;
                }
            }
            _ => return Err(InvalidRequest),
        }
        Ok(json!({"active":self.live,"light":self.data["light"]}))
    }

    fn blocks(&self, e: &Value, actors: &Value, channel: &str, level: Option<u32>) -> Result<bool> {
        if !self.effective() || self.terms.get("boundary").is_none() {
            return Ok(false);
        }
        // Host supplies endpoints and crossings. A through-path may start
        // and finish outside the same envelope.
        let path = &e["paths"][self.id];
        let from = flag(&path["from"])?;
        let to = flag(&path["to"])?;
        let crosses = flag(&path["crosses"])?;
        check(crosses || from == to)?;
        for filter in list(&self.terms["boundary"]["filters"])? {
            if !list(&filter["channels"])?.iter().any(|x| x == channel) {
                continue;
            }
            let applies = match key(&filter["scope"])? {
                "enter" => !from && (to || crosses),
                "exit" => from && crosses,
                "inside" => to,
                "crossing" => crosses,
                _ => return Err(InvalidArtifact),
            };
            if !applies {
                continue;
            }
            if filter["except_original"] == true
                && list(&self.data["original"])?.contains(&e["subject"])
            {
                continue;
            }
            if let Some(types) = filter.get("exempt") {
                let subject = key(&e["subject"])?;
                if actors[subject]["actor"]["scope"] == "object" {
                    continue;
                }
                key(&actors[subject]["type"])?;
                if list(types)?.contains(&actors[subject]["type"]) {
                    continue;
                }
                if channel == "reach" {
                    check(matches!(
                        key(&e["method"])?,
                        "natural"
                            | "melee_weapon"
                            | "reach_weapon"
                            | "ranged_weapon"
                            | "cast_spell"
                    ))?;
                    if list(&filter["methods"])?.contains(&e["method"]) {
                        continue;
                    }
                }
            }
            if filter.get("ceiling").is_some()
                && level.ok_or(InvalidRequest)? > num(&self.data["ceiling"])?
            {
                continue;
            }
            return Ok(true);
        }
        Ok(false)
    }
}

pub(super) fn denied(
    sources: &Sources,
    e: &Value,
    actors: &Value,
    channel: &str,
    level: Option<u32>,
) -> Result<Vec<String>> {
    let mut blocked = vec![];
    for src in sources.values() {
        if src.blocks(e, actors, channel, level)?
            || enclosure::blocks(sources, src, e, actors, channel)?
        {
            blocked.push(src.id.to_owned());
        }
    }
    Ok(blocked)
}

pub(super) fn resolve(sources: &mut Sources, e: &Value, actors: &Value) -> Result<Value> {
    let channel = key(&e["channel"])?;
    let level = match channel {
        "casting" | "effect" | "detection" | "targeting" => {
            let n = num(&e["level"])?;
            check(n <= 9)?;
            Some(n)
        }
        "physical" | "reach" | "ethereal" | "sight" | "sound" | "sensor" | "teleport"
        | "planar" => None,
        "possession" | "Charmed" | "Frightened" | "matter"
            if sources.values().any(|s| s.terms["enclosure"].is_object()) =>
        {
            None
        }
        _ => return Err(InvalidRequest),
    };
    key(&e["subject"])?;
    let mut snapshot = actors.clone();
    if matches!(channel, "physical" | "reach") {
        let subject = key(&e["subject"])?;
        if snapshot[subject].is_object() {
            if let Some(kind) = appearance::masked(sources, subject)? {
                snapshot[subject]["type"] = json!(kind);
            }
        }
    }
    let mut blocked = denied(sources, e, &snapshot, channel, level)?;
    if channel == "targeting" {
        for o in sources.values().filter(|o| {
            o.effective()
                && o.terms.get("protection").is_some()
                && o.data["protected"] == e["subject"]
        }) {
            if key(&e["school"])? == o.terms["protection"]["school"] {
                blocked.push(o.id.to_string());
            }
        }
        blocked.sort();
    }
    if e["kind"] == "attempt" {
        let mut out = json!({"allowed":blocked.is_empty(),"denied_by":blocked});
        if matches!(channel, "teleport" | "planar")
            && blocked
                .iter()
                .any(|k| sources[k.as_str()].terms["enclosure"]["waste"] == true)
        {
            out["wasted"] = json!(true);
        }
        return Ok(out);
    }
    // A movement of the origin can force a crossing and end that
    // origin. Never turn an ordinary denied intent into a committed move.
    check(channel == "physical")?;
    for id in &blocked {
        let field = sources.get_mut(id.as_str()).ok_or(InvalidRequest)?;
        check(
            field.terms["boundary"]["forced_end"] == true
                && e["moved_by"] == field.caster
                && e["moving_source"] == field.id,
        )?;
        field.live = false;
    }
    Ok(json!({"released":blocked}))
}
