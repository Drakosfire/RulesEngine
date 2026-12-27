//! Sampling a supplied point and observing an overlap are separate operations.
use super::*;

pub(super) struct Scene<'a> {
    rule: &'a Value,
    q: &'a Value,
    emitters: Set<String>,
    blocked: bool,
    extinguished: Set<String>,
    color: Value,
}

impl<'a> Scene<'a> {
    pub(super) fn bind(q: &'a Value, p: &Value, r: &'a Value) -> Result<Self> {
        let mut scene = Self {
            rule: r,
            q,
            emitters: Set::new(),
            blocked: false,
            extinguished: Set::new(),
            color: Value::Null,
        };
        let id = key(&q["target"])?;
        let obj = &q["object"];
        let object = || check(obj["id"] == id && obj["kind"] == "object");
        match key(&r["origin"])? {
            "object" => {
                object()?;
                check(q["touch"] == true)?;
                if let Some(sizes) = r.get("sizes") {
                    check(
                        list(sizes)?.contains(&obj["size"])
                            && (obj["carrier"] == q["caster"] || obj["carrier"] == false),
                    )?;
                    scene.color = json!(key(&q["color"])?);
                }
                scene.blocked = flag(&obj["covered"])?;
            }
            "zone" => {
                check(num(&q["distance"])? <= num(&p["feet"])?)?;
                if let Some(item) = q.get("object") {
                    object()?;
                    check(item["carrier"] == false)?;
                    scene.blocked = flag(&item["covered"])?;
                } else {
                    check(q["point"] == q["target"])?;
                }
            }
            "outline" => {
                check(
                    num(&q["distance"])? <= num(&p["feet"])?
                        && list(&r["colors"])?.contains(&q["color"]),
                )?;
                scene.color = q["color"].clone();
                let mut seen = Set::new();
                for member in list(&q["cube"])? {
                    let k = key(&member["actor"])?;
                    check(
                        seen.insert(k) && member["inside"] == true && member["side"] == r["size"],
                    )?;
                    if member["object"] == true {
                        check(member.get("save").is_none() && q["actors"].get(k).is_none())?;
                    } else {
                        check(q["actors"][k]["state"]["target"] == k)?;
                        if check_roll(q, &member["save"], &r["ability"], false)? {
                            continue;
                        }
                    }
                    scene.emitters.insert(k.to_owned());
                }
            }
            "target" | "hand" => check(q["actors"][id]["state"]["target"] == id)?,
            _ => return Err(InvalidArtifact),
        }
        if r["origin"] != "outline" {
            scene.emitters.insert(id.to_owned());
        }
        scene.overlap(q.get("overlaps"))?;
        Ok(scene)
    }

    fn overlap(&mut self, rows: Option<&Value>) -> Result<()> {
        let Some(rows) = rows else { return Ok(()) };
        let mut seen = Set::new();
        for item in list(rows)? {
            let src = key(&item["source"])?;
            let level = num(&item["level"])?;
            check(
                !self.blocked
                    && self.q["cast"] != src
                    && level <= 9
                    && seen.insert(src)
                    && !self.extinguished.contains(src),
            )?;
            if list(&self.rule["dispel"])?.contains(&item["kind"])
                && level <= num(&self.rule["max_level"])?
            {
                self.extinguished.insert(src.to_owned());
            }
        }
        Ok(())
    }

    fn sense(&self, e: &Value, active: bool) -> Result<Value> {
        let r = self.rule;
        let target = key(&e["target"])?;
        let affected = active && self.emitters.contains(target);
        let suppressed = affected && r.get("suppress").is_some();
        let invisible = !list(&e["invisible_sources"])?.is_empty()
            && !suppressed
            && !flag(&e["other_suppression"])?;
        let mut rank = 0;
        let mut dark = false;
        let mut sun = false;
        let mut mundane = 0;
        let mut seen = Set::new();
        for x in list(&e["other"])? {
            let source = key(&x["source"])?;
            check(self.q["cast"] != source && seen.insert(source))?;
            if self.extinguished.contains(source) {
                continue;
            }
            match key(&x["kind"])? {
                "Darkness" => dark = true,
                "Bright Light" | "Dim Light" => {
                    let n = if x["kind"] == "Bright Light" { 2 } else { 1 };
                    if flag(&x["magical"])? {
                        rank = rank.max(n)
                    } else {
                        mundane = mundane.max(n)
                    }
                }
                _ => return Err(InvalidRequest),
            }
        }
        let mut here = Set::new();
        for x in list(&e["distances"])? {
            let src = key(&x["origin"])?;
            check(self.emitters.contains(src) && here.insert(src))?;
            let d = num(&x["feet"])?;
            if !active || self.blocked {
                continue;
            }
            if r["emission"] == "Darkness" {
                dark |= d <= num(&r["radius"])?;
            } else {
                let inner = num(&r["bright"])?;
                if inner > 0 && d <= inner {
                    rank = 2;
                    sun |= r["emission"] == "sunlight";
                } else if d <= inner + num(&r["dim"])? {
                    rank = rank.max(1);
                }
            }
        }
        check(here.len() == self.emitters.len())?;
        if !dark {
            rank = rank.max(mundane);
        }
        let physical = ["Darkness", "Dim Light", "Bright Light"][rank];
        let adjusted = flag(&e["within_darkvision"])? && !dark && rank < 2;
        let seen_as = if adjusted {
            key(&r["vision"][physical])?
        } else {
            physical
        };
        let visible = flag(&e["observer_sees"])?;
        let advantage =
            affected && (r["advantage"] == "always" || (r["advantage"] == "visible" && visible));
        Ok(
            json!({"ambient":physical,"perceived":seen_as,"sunlight":sun,
            "gray":adjusted && rank==0 && r["colors_in_dark"]=="shades_of_gray",
            "invisible_benefits":invisible,"suppressed":suppressed,"incoming_advantage":advantage,
            "invisible_sources":e["invisible_sources"]}),
        )
    }

    pub(super) fn apply(&mut self, e: &Value, active: &mut bool) -> Result<Option<Value>> {
        let result = match key(&e["kind"])? {
            "cover" => {
                check(self.q.get("object").is_some() && e["target"] == self.q["target"])?;
                self.blocked = flag(&e["opaque"])?;
                self.overlap(e.get("overlaps"))?;
                json!({"blocked":self.blocked})
            }
            "overlap" => {
                self.overlap(Some(&e["overlaps"]))?;
                json!({"dispelled":self.extinguished})
            }
            "recast" => {
                check(
                    self.rule["recast"] == true
                        && e["actor"] == self.q["caster"]
                        && e["action"] == self.q["action"],
                )?;
                *active = false;
                Value::Null
            }
            "quench" => {
                check(self.rule["quench"] == false)?;
                json!({"quenched":false})
            }
            "dispel" => {
                check(e["target_source"] == self.q["cast"])?;
                *active = false;
                Value::Null
            }
            "sense" => self.sense(e, *active)?,
            _ => return Ok(None),
        };
        Ok(Some(result))
    }

    pub(super) fn result(self, active: bool) -> Value {
        json!({"emitters":if active{self.emitters}else{Set::new()},"blocked":self.blocked,"dispelled":self.extinguished,"color":self.color,"terms":self.rule})
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dispel_only_named_sources_in_the_level_band() {
        let r = json!({"dispel":["Darkness"],"max_level":3});
        let q = json!({"cast":"now"});
        let mut scene = Scene {
            rule: &r,
            q: &q,
            emitters: Set::new(),
            blocked: false,
            extinguished: Set::new(),
            color: Value::Null,
        };
        let overlaps = json!([{"source":"early","kind":"Darkness","level":3},{"source":"later","kind":"Darkness","level":4}]);
        scene.overlap(Some(&overlaps)).unwrap();
        assert_eq!(scene.extinguished, Set::from(["early".to_owned()]));
        assert!(scene.overlap(Some(&overlaps)).is_err());
    }
}
