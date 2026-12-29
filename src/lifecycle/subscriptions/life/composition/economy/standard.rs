//! Standard forms select consequences from an installed program. The host
//! verifies observations and feature ownership, then commits the matching
//! economy quote and the projected consequences in one transaction.
use super::*;
mod checks;
mod movement;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Form {
    root: String,
    label: String,
    operation: Option<String>,
    terms: Value,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Menu {
    roots: Keys<String>,
    forms: MapOf<String, Form>,
    alternatives: MapOf<String, Keys<String>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    form: String,
    grant: Option<String>,
    facts: Value,
}
pub struct Standard {
    menu: Menu,
    pin: String,
}

impl Standard {
    pub fn install(raw: &str, policy: &mut Policy) -> Result<Self> {
        let v: Value = serde_json::from_str(raw).map_err(|_| InvalidArtifact)?;
        check(
            v["schema"] == "h4.action/1"
                && v["held"] == json!([])
                && key(&v["proof"])?.len() == 64
                && v["ports"].as_object().is_some_and(|o| o.len() == 1),
        )?;
        let port = &v["ports"]["standard"];
        let mut menu: Menu = unpack(port)?;
        check(
            !menu.roots.is_empty()
                && list(&port["roots"])?.len() == menu.roots.len()
                && menu
                    .roots
                    .iter()
                    .all(|k| menu.forms.values().any(|f| f.root == *k))
                && !policy.operations.contains_key("ordinary"),
        )?;
        for (id, f) in &menu.forms {
            check(
                !id.is_empty()
                    && !f.label.is_empty()
                    && !f.root.is_empty()
                    && f.terms.is_object()
                    && f.operation
                        .as_ref()
                        .map_or(!menu.roots.contains(&f.root), |v| {
                            v == "ordinary" || policy.operations.contains_key(v)
                        }),
            )?;
        }
        for targets in menu.alternatives.values() {
            check(!targets.is_empty() && targets.is_subset(&menu.roots))?;
        }
        // Synthetic witnesses need their own installed grant. Paid
        // bundles must settle all terms together via the activation port.
        menu.alternatives.retain(|k, _| {
            policy.operations.get(k).is_some_and(|op| {
                op.requires.as_ref() == Some(k) && op.costs.is_empty() && op.own && op.units == 1
            })
        });
        // The ordinary operation cannot use a restricted extra Action.
        let mut pools = vec!["action"];
        if policy.pools.contains_key("surge") {
            pools.push("surge");
        }
        check(
            policy
                .pools
                .get("action")
                .is_some_and(|p| p.window == "own"),
        )?;
        let ordinary: Op = unpack(&json!({"pools":pools,"own":true,"units":1}))?;
        policy.operations.insert("ordinary".into(), ordinary);
        Ok(Self {
            menu,
            pin: hash(&v),
        })
    }

    pub fn project(&self, input: Value) -> Result<Value> {
        let q: Attempt = unpack(&input)?;
        let f = self.menu.forms.get(&q.form).ok_or(InvalidRequest)?;
        let mut op = f.operation.as_deref();
        if let Some(g) = q.grant.as_deref() {
            check(
                self.menu
                    .alternatives
                    .get(g)
                    .is_some_and(|set| set.contains(&f.root)),
            )?;
            // Never price a grant as an ordinary action. Its installed quote
            // includes the original resource and any independent modifier.
            op = Some(g);
        }
        check(q.facts.is_object())?;
        let kind = q.form.as_str();
        let t = &f.terms;
        let a = &q.facts;
        let result = match kind {
            "assist_attack" | "assist_roll" | "first_aid" | "conceal" | "discover" | "recall"
            | "request" | "ruling" | "escape" => checks::resolve(kind, t, a)?,
            "travel" | "extend" | "posture" | "evade" | "ward" | "interrupt" => {
                movement::resolve(kind, t, a)?
            }
            _ => return Err(InvalidRequest),
        };
        Ok(
            json!({"status":"projected","proof":self.pin,"operation":op,"root":f.root,"result":result}),
        )
    }
}

fn yes(x: &Value) -> Result<bool> {
    x.as_bool().ok_or(InvalidRequest)
}
fn bounded(x: &Value) -> Result<u32> {
    let n = num(x)?;
    check(n <= 100000)?;
    Ok(n)
}
fn term(kind: &str, until: &str, value: Value) -> Value {
    json!({"kind":kind,"until":until,"value":value})
}

#[test]
fn alternate_uses_same_term_and_its_own_price() {
    let mut p:Policy=serde_json::from_value(json!({"pools":{"action":{"window":"own","units":1,"label":"act"}},
    "modifiers":{},"operations":{"granted":{"own":true,"units":1,"pools":["action"],"requires":"granted"}}})).unwrap();
    let b = json!({"schema":"h4.action/1","proof":"a".repeat(64),"held":[],"ports":{"standard":{
        "roots":["step"],"forms":{"ward":{"root":"step","operation":"ordinary","label":"step",
        "terms":{"movement_provokes_for_rest_of_turn":false,"disengage_window":"rest_of_turn"}}},
        "alternatives":{"granted":["step"],"unknown":["step"]}}}});
    let m = Standard::install(&b.to_string(), &mut p).unwrap();
    let ask = |grant: Value| m.project(json!({"grant":grant,"form":"ward","facts":{}}));
    let simple = ask(Value::Null).unwrap();
    let alt = ask(json!("granted")).unwrap();
    assert_eq!(simple["result"], alt["result"]);
    assert_eq!(simple["operation"], "ordinary");
    assert_eq!(alt["operation"], "granted");
    assert!(ask(json!("unknown")).is_err());
}
