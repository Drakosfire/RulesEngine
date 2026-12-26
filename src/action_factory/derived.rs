//! Project from the recorded value and active, source-identified grants.
//! The client never supplies a bonus or replaces the recorded value.
use super::*;

fn compose(base: u64, grants: Vec<(&str, &str, &Value)>) -> Result<Value, EvaluationError> {
    let mut seen = BTreeSet::new();
    let mut best = BTreeMap::new();
    for (source, action, term) in grants {
        if !seen.insert(source)
            || term["modifier"]["property"] != "armor_class"
            || term["modifier"]["order"] != json!(["add", "minimum"])
            || term["ranking"]["same_spell_combines"] != false
            || term["ranking"]["distinct_spell_effects_add"] != true
            || term["ranking"]["same_spell_priority"] != json!(["potency", "recency"])
        {
            return Err(InvalidRequest);
        }
        let m = &term["modifier"];
        let amount = number(&m["value"])?;
        if amount == 0 {
            return Err(InvalidArtifact);
        }
        // Active grants arrive in cast order. Keep suppressed casts for later projections.
        if !matches!(best.get(action),Some((_,old,_)) if *old>amount) {
            best.insert(action, (source, amount, text(&m["operator"])?));
        }
    }
    let (mut total, mut floor) = (base, 0);
    let mut applied = vec![];
    for (action, (id, n, op)) in best {
        match op {
            "add" => total = total.checked_add(n).ok_or(InvalidRequest)?,
            "minimum" => floor = floor.max(n),
            _ => return Err(InvalidArtifact),
        }
        applied.push(json!({"id":id,"action":action,"operator":op,"value":n}));
    }
    Ok(json!({"recorded":base,"effective":total.max(floor),"applied":applied}))
}

impl SaveFactory {
    pub fn armor(&self, input: &Value) -> Result<Value, EvaluationError> {
        let mut grants = vec![];
        for grant in input["grants"].as_array().ok_or(InvalidRequest)? {
            let key = text(&grant["action"])?;
            let step = &self.0.body["decision"]["routes"]
                .as_array()
                .ok_or(InvalidArtifact)?
                .iter()
                .find(|r| r["id"] == key)
                .ok_or(InvalidRequest)?["steps"][0];
            if step["op"] != "derived_ac"
                || step["program"] != grant["program"]
                || step["concentration"] != grant["concentration"]
            {
                return Err(InvalidRequest);
            }
            grants.push((text(&grant["id"])?, key, step));
        }
        compose(number(&input["recorded"])?, grants)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn term(op: &str, n: u64) -> Value {
        json!({"modifier":{"property":"armor_class","operator":op,"value":n,"order":["add","minimum"]},"ranking":{"same_spell_combines":false,"distinct_spell_effects_add":true,"same_spell_priority":["potency","recency"]}})
    }
    #[test]
    fn projection() {
        let a = term("add", 2);
        let b = term("minimum", 17);
        for (base, expected) in [(12, 17), (16, 18), (19, 21)] {
            let r = compose(base, vec![("1", "x", &a), ("2", "y", &b), ("3", "x", &a)]).unwrap();
            assert_eq!(r["effective"], expected);
            assert_eq!(r["applied"][0]["id"], "3");
        }
        assert_eq!(compose(12, vec![("1", "x", &a)]).unwrap()["effective"], 14);
        assert_eq!(compose(12, vec![("2", "y", &b)]).unwrap()["effective"], 17);
        assert_eq!(compose(12, vec![]).unwrap()["effective"], 12);
        assert!(compose(12, vec![("1", "x", &a), ("1", "x", &a)]).is_err());
        assert!(compose(u64::MAX, vec![("1", "x", &a)]).is_err());
    }
}
