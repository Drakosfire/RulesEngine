//! Source motion is one observation on the caster's turn boundary.
//! Crossing groups carry temporal observations. The final snapshot
//! determines persistent coverage, never the list of saving throws.
use super::subscriptions::watches;
use super::*;

pub(super) fn validate(terms: &Value) -> Result<()> {
    let mut crossing = false;
    if let Some(steps) = terms.get("subscriptions") {
        for step in steps.as_object().ok_or(InvalidArtifact)?.values() {
            if watches(step, "crossing")? {
                check(
                    step["shared"] == true && step["once"] == true && step["ability"].is_string(),
                )?;
                crossing = true;
            }
        }
    }
    check(crossing == terms.get("motion").is_some())?;
    if crossing {
        let m = &terms["motion"];
        actions::fields(
            m,
            &[
                "when",
                "feet",
                "direction",
                "choice",
                "range_at_placement_only",
            ],
        )?;
        check(
            m["when"] == "caster_turn_start"
                && num(&m["feet"])? > 0
                && m["direction"] == "away_from_caster"
                && m["choice"].is_boolean()
                && m["range_at_placement_only"] == true,
        )?;
    }
    Ok(())
}

fn direction(rule: &Value, observed: &Value) -> Result<()> {
    actions::fields(observed, &["feet", "away", "choice", "groups", "members"])?;
    check(observed["feet"] == rule["feet"] && observed["away"] == true)?;
    if flag(&rule["choice"])? {
        key(&observed["choice"])?;
    } else {
        check(observed.get("choice").is_none())?;
    }
    Ok(())
}

fn reconcile(
    before: &BTreeMap<String, bool>,
    crossed: &Set<String>,
    members: &[Value],
) -> Result<BTreeMap<String, bool>> {
    let mut after = BTreeMap::new();
    for m in members {
        actions::fields(m, &["actor", "full"])?;
        let id = key(&m["actor"])?;
        check(before.contains_key(id) || crossed.contains(id))?;
        check(after.insert(id.to_owned(), flag(&m["full"])?).is_none())?;
    }
    Ok(after)
}

impl Area<'_> {
    pub(super) fn motion(&mut self, e: &Value, previous: u32) -> Result<Option<Value>> {
        let due = self.terms.get("motion").is_some()
            && self.clock.active
            && self.clock.turn != previous
            && self.clock.own(self.caster);
        if !due {
            check(e.get("motion").is_none())?;
            return Ok(None);
        }
        // Occupancy has validated source, actor, turn owner, monotonic tick
        // and event identity. Never silently skip a mandatory start.
        check(e["kind"] == "turn_start" && e["actor"] == self.caster)?;
        let obs = &e["motion"];
        direction(&self.terms["motion"], obs)?;
        let mut crossed = Set::new();
        let mut groups = Vec::new();
        for group in list(&obs["groups"])? {
            check(self.clock.active)?;
            actions::fields(group, &["actors", "shared"])?;
            let rows = list(&group["actors"])?;
            check(!rows.is_empty())?;
            for row in rows {
                actions::fields(row, &["actor", "answers"])?;
                let id = key(&row["actor"])?;
                self.actor(id)?;
                check(!self.inside(id) && crossed.insert(id.to_owned()))?;
            }
            // The first event of this turn has a fresh charge ledger.
            // Objects may cross but never consume a save or a shared roll.
            let simultaneous = rows
                .iter()
                .filter(|v| v["actor"].as_str().is_some_and(|who| !self.object(who)))
                .count()
                > 1;
            self.shared.clear();
            if simultaneous {
                for (id, step) in self.terms["subscriptions"]
                    .as_object()
                    .ok_or(InvalidArtifact)?
                {
                    if watches(step, "crossing")? {
                        self.shared.insert(
                            id.clone(),
                            outcomes::roll(self.p, self.q, &step["pool"], &group["shared"][id])?,
                        );
                    }
                }
            }
            if let Some(input) = group.get("shared") {
                check(
                    input
                        .as_object()
                        .is_some_and(|o| o.len() == self.shared.len()),
                )?;
            }
            let mut receipts = json!({});
            for row in rows {
                let id = key(&row["actor"])?;
                receipts[id] = self.dispatch(id, Some("crossing"), row)?;
            }
            groups.push(receipts);
            if self.upkeep && self.actors[self.caster]["focus"] != self.q["cast"] {
                self.release();
            }
        }
        self.shared.clear();
        let members = list(&obs["members"])?;
        if self.clock.active {
            self.clock.members = reconcile(&self.clock.members, &crossed, members)?;
        } else {
            check(members.is_empty())?;
        }
        let mut receipt = json!({"instruction":self.terms["motion"],"groups":groups,"members":self.clock.members});
        if let Some(choice) = obs.get("choice") {
            receipt["choice"] = choice.clone();
        }
        Ok(Some(receipt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn passage_is_distinct_from_final_coverage() {
        let before = BTreeMap::from([("out".to_owned(), true), ("stay".to_owned(), false)]);
        let crossed = Set::from(["pass".to_owned(), "new".to_owned()]);
        let stay = json!({"actor":"stay","full":true});
        let new = json!({"actor":"new","full":false});
        let after = reconcile(&before, &crossed, &[stay, new.clone()]).unwrap();
        assert_eq!(
            after,
            BTreeMap::from([("stay".to_owned(), true), ("new".to_owned(), false)])
        );
        assert!(reconcile(&before, &crossed, &[new.clone(), new.clone()]).is_err());
        assert!(reconcile(&before, &Set::new(), &[new]).is_err());
    }
    #[test]
    fn require_only_the_declared_choice() {
        let move_rule = json!({"choice":true,"feet":15});
        let fixed = json!({"choice":false,"feet":15});
        let mut obs = json!({"feet":15,"away":true});
        assert!(direction(&move_rule, &obs).is_err());
        assert!(direction(&fixed, &obs).is_ok());
        obs["choice"] = json!("east");
        assert!(direction(&move_rule, &obs).is_ok());
        assert!(direction(&fixed, &obs).is_err());
        obs["feet"] = json!(10);
        assert!(direction(&move_rule, &obs).is_err());
    }
}
