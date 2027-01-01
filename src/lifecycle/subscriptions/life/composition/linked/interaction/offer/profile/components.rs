//! Multiple independently typed damage amounts belong to one successful hit.
use super::*;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Hit {
    parts: Vec<Value>,
    amounts: BTreeMap<String, u32>,
    incoming: u32,
}

impl Hit {
    fn add(&mut self, kind: &str, base: u32, modifier: i32) -> Result<()> {
        let n = (i64::from(base) + i64::from(modifier)).max(0);
        let amount = u32::try_from(n).map_err(|_| InvalidRequest)?;
        self.incoming = self.incoming.checked_add(amount).ok_or(InvalidRequest)?;
        // Round resistance once per type, even when separated by other components.
        *self.amounts.entry(kind.to_owned()).or_default() += amount;
        self.parts
            .push(json!({"base":base, "modifier":modifier, "kind":kind}));
        Ok(())
    }

    pub(super) fn collect(
        specs: &[Value],
        critical: bool,
        factor: u32,
        session: &mut Session,
    ) -> Result<Option<Self>> {
        check(specs.len() >= 2)?;
        let mut hit = Self::default();
        for (index, part) in specs.iter().enumerate() {
            let kind = key(&part["kind"])?;
            let Some((base, modifier)) = basis(part, critical, factor, session, Some(index))?
            else {
                return Ok(None);
            };
            hit.add(kind, base, modifier)?;
        }
        Ok(Some(hit))
    }

    pub(super) fn settle(
        self,
        frame: (&Life, &Policy),
        victim: &Value,
        mut out: Value,
    ) -> Result<Value> {
        let mut data = victim.clone();
        let target = key(&out["target"])?;
        let critical = flag(&out["critical"])?;
        let state: State = unpack(&data["state"])?;
        let actor: Actor = unpack(&data["actor"])?;
        check(state.target == target && !actor.dead)?;
        let primary = key(&self.parts.first().ok_or(InvalidArtifact)?["kind"])?;
        let allocation = frame.1.mixed(state, primary, &self.amounts)?;
        let applied = settle_impact(
            frame.0,
            &mut data,
            target,
            self.incoming,
            critical,
            actor,
            allocation,
        )?;
        out["damage"] = json!({"components":self.parts});
        out["impact"] = applied;
        out["after"] = data;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_totals_preserve_source_order_and_floor_each_term() {
        let mut hit = Hit::default();
        hit.add("fog", 3, 0).unwrap();
        hit.add("fire", 1, -5).unwrap();
        hit.add("fog", 2, 1).unwrap();
        assert_eq!(hit.incoming, 6);
        assert_eq!(hit.amounts["fog"], 6);
        assert_eq!(hit.amounts["fire"], 0);
        assert_eq!(hit.parts.len(), 3);
        assert_eq!(hit.parts[1]["kind"], "fire");
        assert!(hit.add("fog", u32::MAX, 0).is_err());
    }

    #[test]
    fn critical_multiplies_only_dice_and_binds_answers_to_each_step() {
        let fixed = json!({"fixed":3,"kind":"dust"});
        let roll = json!({"dice":1,"sides":8,"modifier":-1,"average":3,"kind":"wind"});
        let parts = [fixed, roll.clone(), roll];
        let run = |answers: Vec<Value>| {
            let mut session = Session {
                context: "ctx".into(),
                answers: answers.into_iter(),
                pending: None,
            };
            Hit::collect(&parts, true, 3, &mut session).map(|hit| (hit, session.pending))
        };
        let first = run(vec![]).unwrap().1.unwrap();
        assert_eq!(first["decision"]["component"], 1);
        assert_eq!(first["decision"]["damage_type"], "wind");
        assert_eq!(first["decision"]["pools"][0]["dice"], 3);
        assert!(first["decision"].get("average").is_none());
        let a = json!({"request":first["request"],"value":[1,2,3]});
        let second = run(vec![a.clone()]).unwrap().1.unwrap();
        assert_eq!(second["decision"]["component"], 2);
        assert!(run(vec![a.clone(), a.clone()]).is_err());
        let b = json!({"request":second["request"],"value":[3,3,3]});
        let hit = run(vec![a, b]).unwrap().0.unwrap();
        assert_eq!(hit.incoming, 16);
        assert_eq!(hit.amounts["wind"], 13);
        assert_eq!(hit.amounts["dust"], 3);
    }
}
