//! Actor movement uses the existing source clock. Distances and destinations
//! are observations. No pathfinding or inferred source membership occurs.
use super::*;
mod destination;
pub(super) use destination::instant;
pub(super) struct Context<'a> {
    pub(super) life: &'a Life,
    pub(super) policy: &'a Policy,
    pub(super) q: &'a Value,
}
pub(super) fn applies(t: &Value) -> bool {
    [
        "mode",
        "jump",
        "respiration",
        "surface",
        "dash",
        "passage",
        "travel",
        "compel",
        "removal",
    ]
    .iter()
    .any(|k| t.get(k).is_some())
}
pub(super) fn bind(s: &mut Origin, input: &Value, actors: &Value, base: u32) -> Result<()> {
    let t = s.terms;
    if !applies(t) {
        return Ok(());
    }
    if let Some(r) = t.get("recipients") {
        let rows = list(&input["recipients"])?;
        let limit = num(&r["targets"])?
            .checked_add(
                num(&r["growth"])?
                    .checked_mul(s.level.checked_sub(base).ok_or(InvalidRequest)?)
                    .ok_or(InvalidRequest)?,
            )
            .ok_or(InvalidRequest)?;
        check(!rows.is_empty() && rows.len() <= limit as usize)?;
        let mut ids = Set::new();
        for row in rows {
            let who = key(&row["actor"])?;
            let a = &actors[who];
            check(
                a["state"]["target"] == who
                    && a["actor"]["scope"] != "object"
                    && a["dead"] != true
                    && row["willing"] == true
                    && ids.insert(who),
            )?;
            if r["touch"] == true {
                check(row["touch"] == true)?;
            } else {
                check(num(&row["feet"])? <= num(&r["range"])?)?;
            }
        }
        s.data = json!({"recipients":ids,"mode":t["mode"],"respiration":t["respiration"],"surface":t["surface"]});
    }
    if let Some(r) = t.get("passage") {
        let link = &input["link"];
        let entry = key(&link["entry"])?;
        let exit = key(&link["exit"])?;
        check(
            entry != exit
                && link["entry_kind"] == r["medium"]
                && link["exit_kind"] == r["medium"]
                && link["same_plane"] == true
                && link["inanimate"] == true
                && matches!(key(&link["size"])?, "Large" | "Huge" | "Gargantuan")
                && (link["seen"] == true || link["touched"] == true)
                && num(&link["feet"])? <= num(&r["range"])?,
        )?;
        s.data = json!({"entry":entry,"exit":exit});
    }
    if t.get("dash").is_some() {
        s.data = json!({"extra":num(&input["speed"])?,"turn":num(&input["turn"])?});
    }
    if let Some(r) = t.get("removal") {
        let chosen = &input["remove"];
        let who = key(&chosen["id"])?;
        check(
            actors[who].is_object()
                && chosen["visible"] == true
                && num(&chosen["feet"])? <= num(&r["range"])?,
        )?;
        s.data = json!({"away":who,"space":r["space"],"origin":key(&chosen["origin"])?});
    }
    Ok(())
}
fn affected(s: &Origin, who: &str) -> bool {
    s.effective()
        && s.data["recipients"]
            .as_array()
            .is_some_and(|a| a.iter().any(|v| v == who))
}
pub(super) fn mode_speed(sources: &Sources, who: &str, mode: &str, speed: u32) -> Result<u32> {
    let mut best = 0;
    for s in sources
        .values()
        .filter(|s| affected(s, who) && s.terms["mode"]["kind"] == mode)
    {
        let rule = &s.terms["mode"];
        best = best.max(if rule["derived"] == true {
            speed
        } else {
            num(&rule["feet"])?
        });
    }
    Ok(best)
}
pub(super) fn legal(sources: &Sources, e: &Value, actors: &Value, who: &str) -> Result<bool> {
    check(actors[who].is_object())?;
    let mut step = e.clone();
    step["subject"] = json!(who);
    Ok(boundary::denied(sources, &step, actors, "physical", None)?.is_empty())
}

#[derive(Default)]
pub(super) struct Budget {
    used: BTreeMap<(u32, String), u32>,
    extra: BTreeMap<(u32, String), u32>,
}
impl Budget {
    pub(super) fn take(&mut self, e: &Value, who: &str, amount: u32, speed: u32) -> Result<u32> {
        let id = (num(&e["turn"])?, who.to_owned());
        let max = speed
            .checked_add(self.extra.get(&id).copied().unwrap_or(0))
            .ok_or(InvalidRequest)?;
        let used = self.used.entry(id).or_insert(num(&e["already_spent"])?);
        check(*used == num(&e["already_spent"])?)?;
        *used = used.checked_add(amount).ok_or(InvalidRequest)?;
        max.checked_sub(*used).ok_or(InvalidRequest)
    }
    pub(super) fn init(sources: &Sources) -> Result<Self> {
        let mut b = Self::default();
        for s in sources.values().filter(|s| s.terms.get("dash").is_some()) {
            let n = b
                .extra
                .entry((num(&s.data["turn"])?, s.caster.into()))
                .or_default();
            *n = n
                .checked_add(num(&s.data["extra"])?)
                .ok_or(InvalidRequest)?;
        }
        Ok(b)
    }
}
pub(super) fn step(
    sources: &mut Sources,
    e: &Value,
    actors: &Value,
    paid: &mut query::Spent,
    budget: &mut Budget,
) -> Result<Value> {
    let id = key(&e["source"])?;
    let s = &sources[id];
    let who = key(&e["actor"])?;
    let kind = key(&e["kind"])?;
    let t = s.terms;
    check(applies(t) && actors[who].is_object())?;
    if kind == "escape" {
        check(s.effective() && s.data["away"] == who)?;
        let r = &t["removal"];
        query::pay(e, who, &r["action"], paid)?;
        let passed = check_roll(
            &json!({"grant":{"dc":r["dc"]}}),
            &e["roll"],
            &r["check"],
            false,
        )?;
        if passed {
            sources.get_mut(id).ok_or(InvalidRequest)?.live = false;
        }
        return Ok(json!({"passed":passed}));
    }
    if kind == "displace" {
        check(e["observed"] == true && num(&e["feet"])? > 0)?;
        return Ok(json!({"forced":who,"feet":e["feet"],"movement_cost":0}));
    }
    if kind == "dash" {
        check(who == s.caster && s.effective() && num(&e["turn"])? > num(&s.data["turn"])?)?;
        query::pay(e, who, &t["dash"]["repeat"], paid)?;
        let speed = context::speed(sources, who, num(&e["speed"])?)?;
        let extra = budget
            .extra
            .entry((num(&e["turn"])?, who.into()))
            .or_default();
        *extra = extra.checked_add(speed).ok_or(InvalidRequest)?;
        return Ok(json!({"extra":speed}));
    }
    if !s.effective() {
        return Ok(json!({"allowed":false}));
    }
    let pass = kind == "traverse";
    if !pass {
        check(affected(s, who))?;
    }
    if kind == "respire" {
        check(t.get("respiration").is_some())?;
        return Ok(t["respiration"].clone());
    }
    if kind == "submerge" {
        let cross = &t["surface"]["cross"];
        key(cross)?;
        if !flag(&e["fall"])? {
            query::pay(e, who, cross, paid)?;
        }
        return Ok(json!({"passes":true,"heat_unchanged":t["surface"]["heat"]}));
    }
    check(e["owner"] == who)?;
    if !legal(sources, e, actors, who)? {
        return Ok(json!({"allowed":false}));
    }
    let mut speed = num(&e["speed"])?;
    let cost = match kind {
        "travel_step" => {
            let mode = key(&e["mode"])?;
            if mode == "surface" {
                check(t.get("surface").is_some())?;
            } else {
                check(t["mode"]["kind"] == mode)?;
                speed = mode_speed(sources, who, mode, speed)?;
            }
            num(&e["feet"])?
        }
        "leap" => {
            check(
                num(&e["feet"])? <= num(&t["jump"]["maximum"])?
                    && paid.insert((who.into(), num(&e["turn"])?, "jump".into())),
            )?;
            num(&t["jump"]["cost"])?
        }
        "traverse" => {
            check(
                e["entry"] == s.data["entry"]
                    && e["exit"] == s.data["exit"]
                    && e["at_entry"] == true,
            )?;
            num(&t["passage"]["cost"])?
        }
        _ => return Err(InvalidRequest),
    };
    check(cost > 0)?;
    Ok(
        json!({"allowed":true,"cost":cost,"left":budget.take(e,who,cost,context::speed(sources,who,speed)?)?}),
    )
}

// Release is computed after the whole same-tick change. The remaining
// sources, rather than whichever one just ended, determine support.
pub(super) fn release(
    sources: &Sources,
    before: &Set<String>,
    e: &Value,
    out: &mut Value,
) -> Result<()> {
    for id in before {
        let s = &sources[id.as_str()];
        if s.effective() {
            continue;
        }
        if let Some(who) = s.data.get("away") {
            let return_to = &e["returns"][id];
            let place = if flag(&return_to["occupied"])? {
                key(&return_to["nearest_free"])?
            } else {
                key(&s.data["origin"])?
            };
            out["returns"][id] = json!({"actor":who,"space":place});
        }
        if s.terms["mode"]["fall"] == true {
            for actor in list(&s.data["recipients"])? {
                let who = key(actor)?;
                if mode_speed(sources, who, "fly", 0)? > 0 {
                    continue;
                }
                let obs = &e["support"][who];
                let fall = flag(&obs["aloft"])? && !flag(&obs["can_stop"])?;
                out["falls"][who] = json!(fall);
            }
        }
    }
    Ok(())
}
