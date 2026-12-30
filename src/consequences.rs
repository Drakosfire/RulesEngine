//! Composable, pure consequences on the common action representation.
//! The research host supplies a pinned artifact, never client-supplied terms.
use super::{apply, hex_sha256, typed, EvaluationError};
use serde::Deserialize;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

type Row = Map<String, Value>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transitions {
    schema: String,
    proof: String,
    held: Vec<Value>,
    ports: Ports,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Ports {
    consequences: BTreeMap<String, Consequence>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Consequence {
    inputs: BTreeMap<String, Value>,
    steps: Vec<(String, Value)>,
    outputs: Vec<String>,
    proof: String,
}

fn evaluate(expr: &Value, env: &Row) -> Option<Value> {
    if let Some(name) = expr.as_str().and_then(|x| x.strip_prefix('$')) {
        return env.get(name).cloned();
    }
    let Some(form) = expr.as_array() else {
        return Some(expr.clone());
    };
    let (op, rest) = form.split_first()?;
    let op = op.as_str()?;
    match (op, rest) {
        ("literal", [x]) => return Some(x.clone()),
        ("if", [test, a, b]) => {
            return evaluate(
                if evaluate(test, env)?.as_bool()? {
                    a
                } else {
                    b
                },
                env,
            )
        }
        _ => (),
    }
    let args: Vec<_> = rest
        .iter()
        .map(|x| evaluate(x, env))
        .collect::<Option<_>>()?;
    Some(match (op, args.as_slice()) {
        ("not", [x]) => json!(!x.as_bool()?),
        ("mul", [a, b]) => json!(a.as_i64()?.checked_mul(b.as_i64()?)?),
        ("sub", [a, b]) => json!(a.as_i64()?.checked_sub(b.as_i64()?)?),
        ("div", [a, b]) => json!(a.as_i64()?.checked_div_euclid(b.as_i64()?)?),
        ("min", [a, b]) => json!(a.as_i64()?.min(b.as_i64()?)),
        ("max", [a, b]) => json!(a.as_i64()?.max(b.as_i64()?)),
        ("count", [a]) => json!(a.as_array()?.len()),
        ("set_equal", [a, b]) => {
            let (mut a, mut b) = (a.as_array()?.clone(), b.as_array()?.clone());
            for v in [&mut a, &mut b] {
                v.sort_by_key(Value::to_string);
                if v.windows(2).any(|p| p[0] == p[1]) {
                    return None;
                }
            }
            json!(a == b)
        }
        ("choose", [vs, i]) => vs
            .as_array()?
            .get(usize::try_from(i.as_u64()?).ok()?)?
            .clone(),
        ("sum", [vs]) => apply("add", vs.as_array()?)?,
        _ => apply(op, &args)?,
    })
}

fn matches_input(spec: &Value, v: &Value) -> bool {
    if let (Some(length), Some(each)) = (spec["length"].as_u64(), spec.get("each")) {
        return v.as_array().is_some_and(|xs| {
            xs.len() as u64 == length && xs.iter().all(|x| matches_input(each, x))
        });
    }
    if let Some(t) = spec.as_str() {
        return typed(t, v);
    }
    if let Some(bounds) = spec.as_array() {
        return match bounds.as_slice() {
            [a, b] if a.is_i64() && b.is_i64() => v
                .as_i64()
                .is_some_and(|x| a.as_i64() <= Some(x) && Some(x) <= b.as_i64()),
            xs => xs.iter().all(Value::is_string) && xs.contains(v),
        };
    }
    false
}
impl Transitions {
    pub fn install(raw: &str, pin: &str) -> Result<Self, EvaluationError> {
        use EvaluationError::InvalidArtifact;
        if hex_sha256(raw.as_bytes()) != pin {
            return Err(InvalidArtifact);
        }
        let p: Self = serde_json::from_str(raw).map_err(|_| InvalidArtifact)?;
        if p.schema != "h4.action/1"
            || !p.held.is_empty()
            || p.proof.len() != 64
            || p.ports.consequences.is_empty()
            || p.ports
                .consequences
                .values()
                .any(|v| v.proof.len() != 64 || v.outputs.is_empty() || v.steps.is_empty())
        {
            return Err(InvalidArtifact);
        }
        Ok(p)
    }
    pub fn project(&self, query: Value) -> Option<Value> {
        if query.as_object()?.len() != 2 {
            return None;
        }
        let term = self.ports.consequences.get(query.get("key")?.as_str()?)?;
        let mut env = query.get("facts")?.as_object()?.clone();
        if env.len() != term.inputs.len()
            || !term
                .inputs
                .iter()
                .all(|(k, s)| env.get(k).is_some_and(|v| matches_input(s, v)))
        {
            return None;
        }
        for (k, expr) in &term.steps {
            let v = evaluate(expr, &env)?;
            if k == "?" {
                if !v.as_bool()? {
                    return None;
                }
            } else if env.insert(k.clone(), v).is_some() {
                return None;
            }
        }
        let mut out = Row::new();
        for k in &term.outputs {
            out.insert(k.clone(), env.remove(k)?);
        }
        Some(json!({"decision":out,"proof":term.proof}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_and_closed_inputs() {
        let raw=json!({"schema":"h4.action/1","held":[],"proof":"a".repeat(64),"ports":{"consequences":{"station":{
          "inputs":{"fuel":[0,12],"distance":[1,15]},"steps":[["?",["le","$distance","$fuel"]],["left",["sub","$fuel","$distance"]]],"outputs":["left"],"proof":"b".repeat(64)}}}}).to_string();
        assert!(Transitions::install(&raw, "").is_err());
        let policy = Transitions::install(&raw, &hex_sha256(raw.as_bytes())).unwrap();
        let ask = |facts: Value| policy.project(json!({"key":"station","facts":facts}));
        assert_eq!(
            ask(json!({"fuel":9,"distance":4})).unwrap()["decision"]["left"],
            5
        );
        for bad in [
            json!({"fuel":1,"distance":3}),
            json!({"fuel":true,"distance":1}),
            json!({"fuel":9}),
            json!({"fuel":10,"distance":1,"left":4}),
        ] {
            assert!(ask(bad).is_none())
        }
        for bad in [
            json!(["div", 1, 0]),
            json!(["mul", i64::MAX, 2]),
            json!(["unknown", 2]),
            json!("$missing"),
        ] {
            assert!(evaluate(&bad, &Row::new()).is_none())
        }
    }
}
