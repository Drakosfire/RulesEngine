//! One area in one private replay. The host supplies membership and distance,
//! never grants, recipients of a save, or its outcome.
use super::*;
use occupancy::Occupancy;
use std::collections::BTreeMap;
mod exposure;
mod motion;
mod observe;
mod subscriptions;

struct Area<'a> {
    life: &'a Life,
    policy: &'a Policy,
    terms: &'a Value,
    q: &'a Value,
    p: &'a Value,
    caster: &'a str,
    clock: Occupancy,
    actors: Value,
    grant: Set<String>,
    seen: Set<String>,
    shared: BTreeMap<String, u32>,
    travel: BTreeMap<String, u32>,
    upkeep: bool,
}
fn flag(v: &Value) -> Result<bool> {
    v.as_bool().ok_or(InvalidRequest)
}

impl Area<'_> {
    fn inside(&self, id: &str) -> bool {
        self.clock.members.contains_key(id)
    }
    fn full(&self, id: &str) -> bool {
        self.clock.members.get(id) == Some(&true)
    }
    fn active(&self, id: &str) -> bool {
        self.grant.contains(id)
    }
    fn release(&mut self) {
        self.clock.release();
        if self.terms["save"]["grant"]["until"] != "end_of_current_turn" {
            self.grant.clear();
        }
        if self.upkeep && self.actors[self.caster]["focus"] == self.q["cast"] {
            self.actors[self.caster]["focus"] = Value::Null;
        }
    }
    fn actor(&self, who: &str) -> Result<()> {
        let data = &self.actors[who];
        check(
            data["state"]["target"] == who
                && data["actor"].is_object()
                && data["immunities"].is_array()
                && (data["focus"].is_string() || data.get("focus") == Some(&Value::Null)),
        )
    }
    fn object(&self, who: &str) -> bool {
        self.actors[who]["object"] == true
    }
    fn status(&self, who: &str) -> Value {
        let pass = &self.terms["passive"];
        let grant = &self.terms["save"]["grant"];
        let active = self.active(who);
        let inside = self.inside(who);
        let silent = self.full(who) && pass["silence"] == true;
        let movement = self.actors[who]["actor"]["prone"] == true;
        json!({"inside":inside,"deafened":silent && !self.object(who) && !self.immune(who,"Deafened"),
          "thunder_immunity":silent,"verbal_blocked":inside && pass["silence"]==true,
          "truth_required":active && inside && self.terms["save"]["truth"]==true,
          "condition":if active{grant["label"].clone()}else{Value::Null},
          "speed_zero":active && grant["speed_zero"]==true,
          "prone":movement,"obscured":inside && pass["obscured"]==true,
          "terrain":inside && pass.get("terrain").is_some()})
    }
    fn event(&mut self, e: &Value) -> Result<Value> {
        let who = key(&e["actor"])?;
        self.actor(who)?;
        self.actor(key(&e["owner"])?)?;
        let kind = key(&e["kind"])?;
        let turn = self.clock.turn;
        let occurrence = self.clock.observe(e)?;
        let moved = self.motion(e, turn)?;
        if self.clock.turn != turn && self.terms["save"]["grant"]["until"] == "end_of_current_turn"
        {
            self.grant.clear();
        }
        if !self.clock.active {
            self.release();
        }
        let passive = &self.terms["passive"];
        match kind {
            "wind" if passive["strong_wind_disperses"] == true && flag(&e["strong"])? => {
                self.release()
            }
            "concentration_end" => {
                check(self.upkeep && self.q["caster"] == who && self.q["cast"] == e["cast"])?;
                self.release();
            }
            "end_area" => {
                check(e["confirmed"] == true)?;
                self.release();
            }
            _ => {}
        }
        let mut result = self.expose(who, occurrence, e)?;
        if let Some(receipt) = moved {
            result["motion"] = receipt;
        }
        if self.upkeep && self.actors[self.caster]["focus"] != self.q["cast"] {
            self.release();
        }
        if kind == "turn_end" && self.terms["save"]["grant"]["until"] == "end_of_current_turn" {
            self.grant.remove(who);
        }
        if kind == "enter"
            && self.clock.active
            && passive["douse_flames"] == true
            && e["exposed_flame"] == true
        {
            result["extinguished"] = json!(true);
        }
        let extra = self.observe(who, kind, e)?;
        if !extra.is_null() {
            result["effect"] = extra;
        }
        if self.upkeep && self.actors[self.caster]["focus"] != self.q["cast"] {
            self.release();
        }
        result["state"] = self.status(who);
        result["active"] = json!(self.clock.active);
        result["id"] = e["id"].clone();
        Ok(result)
    }
}

fn shape(p: &Value, q: &Value, s: &Value) -> Result<Value> {
    let origin = &q["origin"];
    check(
        num(&origin["feet"])? <= num(&p["feet"])?
            && (s["visible"] == false || origin["visible"] == true),
    )?;
    let mut out = s.clone();
    if let Some(growth) = s.get("extra") {
        let steps = num(&q["slot"])?
            .checked_sub(num(&p["level"])?)
            .ok_or(InvalidRequest)?;
        out["radius"] = json!(num(&s["radius"])?
            .checked_add(num(growth)?.checked_mul(steps).ok_or(InvalidRequest)?)
            .ok_or(InvalidRequest)?);
    }
    if s["kind"] == "wall" {
        let limit = match key(&origin["layout"])? {
            "ring" => "max_ring_diameter_feet",
            "line" => "max_straight_length_feet",
            _ => return Err(InvalidRequest),
        };
        let length = num(&origin["extent"])?;
        check(length > 0 && length <= num(&s[limit])?)?;
        if s["solid"] == true {
            check(origin["solid"] == true)?;
            let ring = origin["layout"] == "ring";
            if ring && s["fixed_diameter"] == true {
                check(length == num(&s[limit])?)?;
            }
            let limit = num(if ring {
                &s["ring_height"]
            } else {
                &s["height_feet"]
            })?;
            let height = if ring && s["variable_height"] == true {
                num(&origin["height"])?
            } else {
                check(origin.get("height").is_none_or(|v| v == limit))?;
                limit
            };
            check(height > 0 && height <= limit)?;
            out["height"] = json!(height);
            if let Some(v) = origin.get("side") {
                out["side"] = v.clone();
            }
        }
        out["layout"] = origin["layout"].clone();
        out["extent"] = json!(length);
    }
    Ok(out)
}

pub(super) fn resolve(life: &Life, policy: &Policy, p: &Value, q: &Value) -> Result<Value> {
    let source = key(&q["cast"])?;
    check(p["duration"]["concentration"] == p["concentration"] && num(&q["grant"]["dc"])? > 0)?;
    let caster = key(&q["caster"])?;
    let t = &p["ports"]["area"];
    actions::fields(
        t,
        &[
            "shape",
            "passive",
            "save",
            "travel",
            "subscriptions",
            "motion",
        ],
    )?;
    motion::validate(t)?;
    let bound = shape(p, q, &t["shape"])?;
    let clock = Occupancy::new(
        num(&q["start"])?,
        num(&p["duration"]["rounds"])?,
        source,
        caster,
        num(&q["turn"])?,
    )?;
    let mut a = Area {
        life,
        policy,
        terms: t,
        q,
        p,
        caster,
        clock,
        actors: q["actors"].clone(),
        grant: Set::new(),
        seen: Set::new(),
        shared: BTreeMap::new(),
        travel: BTreeMap::new(),
        upkeep: flag(&p["concentration"])?,
    };
    a.actor(caster)?;
    check(
        !a.object(caster)
            && a.actors[caster]["actor"]["dead"] != true
            && a.actors[caster]["focus"] != source,
    )?;
    check(
        q["actors"]
            .as_object()
            .ok_or(InvalidRequest)?
            .values()
            .all(|v| v["focus"] != source),
    )?;
    let prior = a.actors[caster]["focus"].clone();
    let casting_focus = p["activation"][key(&q["casting"]["mode"])?]["focus"] == true;
    if a.upkeep {
        a.actors[caster]["focus"] = json!(source);
    } else if casting_focus {
        a.actors[caster]["focus"] = Value::Null;
    }
    let mut initial = json!({});
    let members = list(&q["members"])?;
    let selected = list(&q["selected"])?;
    check(members.len() == selected.len())?;
    // Snapshot all occupants before applying simultaneous appearance saves.
    for row in selected {
        let who = key(&row["actor"])?;
        a.actor(who)?;
        check(members.contains(&row["actor"]))?;
        a.clock.install(who, flag(&row["full"])?)?;
    }
    a.prepare(selected)?;
    for row in selected {
        let who = key(&row["actor"])?;
        let mut receipt = a.expose(who, Some("initial"), row)?;
        if t["passive"]["douse_flames"] == true && row["exposed_flame"] == true {
            receipt["extinguished"] = json!(true);
        }
        receipt["state"] = a.status(who);
        initial[who] = receipt;
    }
    if a.upkeep && a.actors[caster]["focus"] != source {
        a.release();
    }
    let mut trace = vec![];
    for event in list(&q["events"])? {
        trace.push(a.event(event)?);
    }
    Ok(
        json!({"source":source,"shape":bound,"until":a.clock.expiry,"initial":initial,"trace":trace,
      "active":a.clock.active,"members":a.clock.members,"grants":a.grant,"actors":a.actors,"passive":t["passive"],
      "replaced":if a.upkeep||casting_focus{prior}else{Value::Null}}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scale_shape_without_changing_effect_duration() {
        let s = json!({"kind":"sphere","radius":15,"extra":5,"visible":true});
        let p = json!({"level":2,"feet":60});
        let mut q = json!({"origin":{"feet":60,"visible":true},"slot":5});
        assert_eq!(shape(&p, &q, &s).unwrap()["radius"], 30);
        q["origin"]["visible"] = json!(false);
        assert!(shape(&p, &q, &s).is_err());
        q["origin"]["visible"] = json!(true);
        q["slot"] = json!(1);
        assert!(shape(&p, &q, &s).is_err());
    }
    #[test]
    fn solid_line_uses_the_wall_geometry_units() {
        let s = json!({"kind":"wall","solid":true,"max_straight_length_feet":60,
            "height_feet":10,"ring_height":20,"visible":false});
        let p = json!({"feet":60});
        let mut q = json!({"origin":{"feet":30,"layout":"line","extent":60,"solid":true}});
        assert_eq!(shape(&p, &q, &s).unwrap()["height"], 10);
        q["origin"]["height"] = json!(20);
        assert!(shape(&p, &q, &s).is_err());
    }

    #[test]
    fn shape_limits_depend_on_layout() {
        let s = json!({"kind":"wall","max_ring_diameter_feet":40,"max_straight_length_feet":80,"visible":false});
        let p = json!({"feet":60});
        let mut q = json!({"origin":{"feet":40,"layout":"line","extent":50}});
        assert!(shape(&p, &q, &s).is_ok());
        q["origin"]["layout"] = json!("ring");
        assert!(shape(&p, &q, &s).is_err());
    }
}

// Resolve the same observed relationship for area and strike grants.
// Opposing contributions are combined by the caller's contest.
pub(super) fn posture_modes(
    source_down: bool,
    target: Option<&Value>,
    feet: &Value,
) -> Result<(bool, bool)> {
    match target {
        None => Ok((false, source_down)),
        Some(g) => {
            let close = num(feet)? <= num(&g["near"])?;
            Ok((close, source_down || !close))
        }
    }
}
