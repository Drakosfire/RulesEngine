//! Bounded pure operations. A missing input or malformed lookup never defaults.
use serde_json::{json, Value};
use std::collections::BTreeSet;

pub fn typed(kind: &str, v: &Value) -> bool {
    match kind {
        "id" => v.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 256),
        "optional_id" => v.is_null() || typed("id", v),
        "integer" => v.as_i64().is_some(),
        "boolean" => v.is_boolean(),
        "ids" => v
            .as_array()
            .is_some_and(|a| a.len() <= 256 && a.iter().all(|x| typed("id", x))),
        "integers" | "flags" => v.as_object().is_some_and(|m| {
            m.len() <= 256
                && m.values().all(|v| {
                    if kind == "flags" {
                        v.is_boolean()
                    } else {
                        v.as_i64().is_some()
                    }
                })
        }),
        _ => false,
    }
}

pub fn apply(op: &str, args: &[Value]) -> Option<Value> {
    Some(match (op, args) {
        ("eq", [a, b]) => json!(a == b),
        ("le", [a, b]) => json!(a.as_i64()? <= b.as_i64()?),
        ("between", [v, lo, hi]) => json!((lo.as_i64()?..=hi.as_i64()?).contains(&v.as_i64()?)),
        ("copy", [v]) => v.clone(),
        ("in", [x, items]) => json!(items.as_array()?.contains(x)),
        ("lookup", [table, k]) => table.as_object()?.get(k.as_str()?)?.clone(),
        ("column", [rows, headers, key]) => {
            let col = headers.as_array()?.iter().position(|h| h == key)?;
            Value::Array(
                rows.as_array()?
                    .iter()
                    .map(|r| r.get(col).cloned())
                    .collect::<Option<_>>()?,
            )
        }
        ("any_flag", [map, keys]) => {
            let mut result = false;
            for k in keys.as_array()? {
                result |= map.get(k.as_str()?)?.as_bool()?;
            }
            json!(result)
        }
        ("subset", [items, pool, count]) => {
            let list = items.as_array()?;
            let allowed = pool.as_array()?;
            let ids: BTreeSet<_> = list.iter().map(Value::as_str).collect::<Option<_>>()?;
            json!(
                ids.len() == list.len()
                    && count.as_u64()? == list.len() as u64
                    && list.iter().all(|x| allowed.contains(x))
            )
        }
        ("all" | "any", items) if !items.is_empty() => {
            let flags: Vec<_> = items.iter().map(Value::as_bool).collect::<Option<_>>()?;
            json!(if op == "all" {
                flags.iter().all(|x| *x)
            } else {
                flags.contains(&true)
            })
        }
        ("add", items) if !items.is_empty() => json!(items
            .iter()
            .try_fold(0i64, |n, x| n.checked_add(x.as_i64()?))?),
        ("range", [table, v]) => {
            let mut found = None;
            for row in table.as_array()? {
                if (row["min"].as_i64()?..=row["max"].as_i64()?).contains(&v.as_i64()?) {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(row["modifier"].as_i64()?);
                }
            }
            json!(found?)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn malformed_inputs_hold() {
        assert_eq!(apply("add", &[json!(i64::MAX), json!(1)]), None);
        assert_eq!(apply("any_flag", &[json!({}), json!(["X"])]), None);
        assert_eq!(apply("other", &[]), None);
        let row = json!({"min":1,"max":7,"modifier":8});
        assert_eq!(apply("range", &[json!([row, row]), json!(4)]), None);
        assert_eq!(
            apply("subset", &[json!(["x", "x"]), json!(["x"]), json!(2)]),
            Some(json!(false))
        );
    }
}
