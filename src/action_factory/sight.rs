//! Isolate what active grants contribute at a GM-supplied distance.
//! No line of sight, hidden status, light source or geometry is inferred.
use super::*;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    recipient: String,
    distance_feet: u64,
    grants: Vec<Grant>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Grant {
    id: String,
    recipient: String,
    action: String,
    program: String,
    remaining_cycles: u64,
}

impl SaveFactory {
    pub fn sight(&self, input: &Value) -> Result<Value, EvaluationError> {
        let q: Query = serde_json::from_value(input.clone()).map_err(|_| InvalidRequest)?;
        if q.recipient.trim().is_empty() {
            return Err(InvalidRequest);
        }
        let routes = self.0.body["decision"]["routes"]
            .as_array()
            .ok_or(InvalidArtifact)?;
        let mut ids = BTreeSet::new();
        let mut ranges = BTreeMap::<String, u64>::new();
        let mut facts = BTreeMap::<String, Value>::new();
        for grant in q.grants {
            if grant.id.trim().is_empty()
                || grant.recipient.trim().is_empty()
                || !ids.insert(grant.id)
            {
                return Err(InvalidRequest);
            }
            let step = &routes
                .iter()
                .find(|r| r["id"] == grant.action)
                .ok_or(InvalidRequest)?["steps"][0];
            let change = &step["change"];
            if step["op"] != "timed_touch"
                || step["program"] != grant.program
                || change["kind"] != "grant_sense"
                || grant.remaining_cycles > number(&change["remaining_cycles"])?
            {
                return Err(InvalidRequest);
            }
            if grant.remaining_cycles == 0 || grant.recipient != q.recipient {
                continue;
            }
            let feet = number(&change["feet"])?;
            let range = ranges
                .entry(text(&change["sense"])?.to_owned())
                .or_default();
            *range = (*range).max(feet);
            if feet < q.distance_feet {
                continue;
            }
            let capabilities = &change["capabilities"];
            if !capabilities.is_object() {
                return Err(InvalidArtifact);
            }
            // Keep distinct senses independent. A rule for one sense cannot
            // limit another or be chained into its light transformation.
            let key = text(&change["sense"])?.to_owned();
            if let Some(previous) = facts.insert(key, capabilities.clone()) {
                if previous != *capabilities {
                    return Ok(hold("competing sensory consequences"));
                }
            }
        }
        Ok(json!({"ranges":ranges,"within_range":facts}))
    }
}
