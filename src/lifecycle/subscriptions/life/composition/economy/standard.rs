//! Standard forms select consequences from an installed program. The host
//! verifies observations and feature ownership, then commits the matching
//! economy quote and the projected consequences in one transaction.
use super::*;
mod checks;
mod choices;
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
    held: Option<Value>,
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

    /// Only installed grants may introduce an additional movement cost.
    pub fn with_posture(&self, input: &mut Value, roster: &roster::Roster) -> Result<()> {
        let kind = key(&input["form"])?;
        let grant = roster.posture(&input["facts"]["posture_source"])?;
        let terms = &self.menu.forms.get("posture").ok_or(InvalidArtifact)?.terms;
        let extra = movement::crawl(kind, terms, &input["facts"], grant)?;
        let facts = input["facts"].as_object_mut().ok_or(InvalidRequest)?;
        facts.remove("posture_source");
        if let Some(cost) = extra {
            facts.insert("surcharge".into(), json!(cost));
        }
        Ok(())
    }

    pub fn evaluate(
        &self,
        life: &Life,
        policy: &crate::damage::allocation::Policy,
        input: Value,
    ) -> Result<Value> {
        let mut output = self.project(input.clone())?;
        let d = &mut output["result"];
        if d["kind"] == "strike" && d["hit"] == true {
            let facts = &input["facts"];
            d["impact"] = impact(
                life,
                policy,
                &mut facts["defender"].clone(),
                key(&facts["target"])?,
                &json!({"kind":d["type"]}),
                num(&d["damage"])?,
                yes(&d["critical"])?,
            )?;
        }
        Ok(output)
    }

    fn project(&self, input: Value) -> Result<Value> {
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
        check(q.facts.is_object() && q.facts.get("posture_source").is_none())?;
        let kind = q.form.as_str();
        let t = &f.terms;
        let a = &q.facts;
        if let Some(h) = q.held {
            check(
                q.grant.is_none()
                    && h["choice"] == q.form
                    && yes(&h["triggered"])?
                    && yes(&h["active"])?
                    && kind != "reserve"
                    && (self.menu.roots.contains(&f.root) || kind == "travel"),
            )?;
            if kind == "cast" {
                check(key(&h["spell"])? == key(&a["spell"])? && yes(&h["concentrating"])?)?;
            }
            op = Some("respond");
        }
        let result = match kind {
            "reserve" => choices::reserve(&self.menu, t, a)?,
            "weapon" | "cast" | "strike" | "seize" | "displace" | "release" | "interact"
            | "object" => choices::resolve(kind, t, a)?,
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

#[test]
fn prepared_magic_needs_payment_then_same_spell_and_concentration() {
    let menu:Menu=unpack(&json!({"roots":["prepare","magic"],"alternatives":{},"forms":{
        "cast":{"label":"Magic","root":"magic","operation":"Magic","terms":{}},
        "reserve":{"label":"Ready","root":"prepare","operation":"ordinary","terms":{"until":"next_start",
            "when":"after_trigger","response":"respond","pay_spell":"on_prepare","requires_concentration":true,"eligible_casting_time":"action"}}}})).unwrap();
    let m = Standard {
        menu,
        pin: "test".into(),
    };
    let mut prep = json!({"form":"reserve","facts":{"trigger":"gate opens","choice":"cast","casting_time":"action","spell":"a","paid":false}});
    assert!(m.project(prep.clone()).is_err());
    prep["facts"]["paid"] = json!(true);
    let v = m.project(prep).unwrap();
    assert_eq!(v["operation"], "ordinary");
    assert_eq!(v["result"]["value"]["spell"], "a");
    let q = json!({"form":"cast","facts":{"spell":"a"},"held":{"choice":"cast","spell":"a","triggered":true,"active":true,"concentrating":true}});
    assert_eq!(m.project(q.clone()).unwrap()["operation"], "respond");
    for (k, x) in [
        ("choice", json!("strike")),
        ("spell", json!("b")),
        ("triggered", json!(false)),
        ("active", json!(false)),
        ("concentrating", json!(false)),
    ] {
        let mut bad = q.clone();
        bad["held"][k] = x;
        assert!(m.project(bad).is_err());
    }
}
