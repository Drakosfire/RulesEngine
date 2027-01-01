//! A read-only point-in-time decision. No inferred elapsed time or item benefits.
use super::{instance_limits::Limits, progression::Progression};
use rulesengine::lifecycle::subscriptions::life::applicability::recipients::Requirements;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

const PIN: &str = "f86d098494182e5cf1b6c6c55ee95f695810d5137ed19286036fc0b856482e74";
#[derive(Deserialize)]
struct Interval {
    minutes: u64,
    minimum_start: u64,
    interruptions: Vec<String>,
}
#[derive(Deserialize)]
struct Separation {
    over_feet: u64,
    at_least_minutes: u64,
}
#[derive(Deserialize)]
struct End {
    replacement: String,
    separation: Separation,
}
#[derive(Deserialize)]
pub(super) struct Lifecycle {
    interval: Interval,
    clock: String,
    end: End,
    bindings: BTreeMap<String, String>,
    domain: String,
    sources: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rest {
    id: String,
    clock: String,
    actor: String,
    focus: Vec<String>,
    start_points: Option<u64>,
    minutes: Option<u64>,
    qualifying_activity: Option<bool>,
    contact: Option<bool>,
    interruptions: Option<Vec<String>>,
    used_for_inspection: Option<bool>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Replacement {
    event: String,
    actor: String,
    instance: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Span {
    min_feet: u64,
    continuous_minutes: u64,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Intent {
    Begin,
    Observe,
    Release,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    snapshot: Value,
    intent: Intent,
    dead: Option<bool>,
    blocked: Option<bool>,
    rest: Option<Rest>,
    // Some(empty) is a known absence. None means the host did not observe it.
    replacements: Option<Vec<Replacement>>,
    separation: Option<Span>,
}

fn valid(id: &str) -> bool {
    !id.is_empty() && id.trim() == id && id.len() <= 256
}

impl Lifecycle {
    pub(super) fn admit(raw: &str, capacity: &str) -> Option<Self> {
        if format!("{:x}", Sha256::digest(raw.as_bytes())) != PIN {
            return None;
        }
        let mut v: Value = serde_json::from_str(raw).ok()?;
        if v["schema"] != "h4.action/1"
            || v["held"] != json!([])
            || v["ports"].as_object()?.len() != 1
        {
            return None;
        }
        let p = &mut v["ports"]["instance_lifecycle"];
        // Only this shape is executable. Other policies require new semantics.
        if p["op"] != "instance_lifecycle"
            || p["capacity"] != capacity
            || p["begin"]
                != json!({"contact":true,"distinct":true,"exclusive":true,"fail_on_interrupt":true})
            || p["inspect"]["reveals_block"] != false
            || p["end"]["death"] != true
            || p["end"]["prerequisite"] != true
            || p["end"]["release"] != json!({"focused":true,"blocked":true})
        {
            return None;
        }
        serde_json::from_value(p.take()).ok()
    }

    pub(super) fn evaluate(
        &self,
        raw: Value,
        limits: &Limits,
        progression: &Progression,
        recipients: &Requirements,
    ) -> Option<Value> {
        raw.as_object()?;
        if ["rest", "separation"]
            .iter()
            .any(|k| !raw[*k].is_null() && !raw[*k].is_object())
            || raw["replacements"]
                .as_array()
                .is_some_and(|a| a.iter().any(|x| !x.is_object()))
        {
            return None;
        }
        let mut q: Request = serde_json::from_value(raw).ok()?;
        let answer = limits.evaluate(q.snapshot.take(), progression, recipients)?;
        let recipient = &answer["recipient"];
        let capacity = &answer["capacity"];
        let actor = recipient["actor"].as_str()?;
        let instance = answer["instance"].as_str()?;
        let source = recipient["source"].as_str()?;
        let state = capacity["decision"].as_str()?;
        let (decision, reason) = if let Some(witness) = self.bindings.get(source) {
            if capacity["domain"] != self.domain || recipient["evidence"].as_str()? != witness {
                return None;
            }
            self.decide(&q, actor, instance, state, recipient["decision"].as_str()?)?
        } else if state == "unspecified" {
            ("unspecified", "heading")
        } else {
            return None;
        };
        let rule = self.sources.get(match reason {
            "death" | "prerequisite" | "separation" => "terminate",
            _ => reason,
        });
        Some(
            json!({"snapshot":answer,"decision":decision,"reason":reason,"rule":rule,"interval":q.rest.as_ref().map(|r|&r.id)}),
        )
    }

    fn decide(
        &self,
        q: &Request,
        actor: &str,
        instance: &str,
        capacity: &str,
        recipient: &str,
    ) -> Option<(&'static str, &'static str)> {
        let begin = q.intent == Intent::Begin;
        if q.intent == Intent::Observe && q.rest.is_some() {
            return None;
        }
        if let Some(rest) = &q.rest {
            if rest.actor != actor
                || !valid(&rest.id)
                || rest.clock != self.clock
                || !rest.focus.iter().all(|s| valid(s))
                || rest
                    .interruptions
                    .iter()
                    .flatten()
                    .any(|e| !self.interval.interruptions.contains(e))
            {
                return None;
            }
        }
        if let Some(events) = &q.replacements {
            if events.len() > 1
                || events.iter().any(|r| {
                    !valid(&r.actor)
                        || r.actor == actor
                        || r.instance != instance
                        || r.event != self.end.replacement
                })
            {
                return None;
            }
        }
        if begin {
            if capacity == "already_active" {
                return Some(("already_active", "capacity"));
            }
            if q.dead == Some(true) || recipient == "excluded" {
                return Some(("blocked", "recipient"));
            }
            if matches!(capacity, "copy_limit" | "total_limit") {
                return Some(("blocked", "capacity"));
            }
            if capacity != "available" {
                return Some(("unknown", "capacity"));
            }
            if !matches!(recipient, "applies" | "unrestricted") || q.dead.is_none() {
                return Some(("unknown", "recipient"));
            }
            if q.replacements.as_ref().is_none_or(|v| !v.is_empty()) {
                return Some(("unknown", "replace"));
            }
        } else {
            if capacity != "already_active" {
                return None;
            }
            if q.dead == Some(true) {
                return Some(("end", "death"));
            }
            if recipient == "excluded" {
                return Some(("end", "prerequisite"));
            }
            if q.replacements.as_ref().is_some_and(|v| !v.is_empty()) {
                return Some(("end", "replace"));
            }
            if q.separation.as_ref().is_some_and(|s| {
                s.min_feet > self.end.separation.over_feet
                    && s.continuous_minutes >= self.end.separation.at_least_minutes
            }) {
                return Some(("end", "separation"));
            }
            if q.dead.is_none()
                || recipient == "unknown"
                || q.replacements.is_none()
                || q.separation.is_none()
            {
                return Some(("unknown", "terminate"));
            }
            if q.intent == Intent::Observe {
                return Some(("retain", "terminate"));
            }
            match q.blocked {
                Some(true) => return Some(("blocked", "block")),
                None => return Some(("unknown", "block")),
                _ => (),
            }
        }
        let Some(rest) = &q.rest else {
            return Some(("unknown", "interval"));
        };
        if rest.interruptions.as_ref().is_some_and(|v| !v.is_empty()) {
            return Some(("blocked", "interrupt"));
        }
        if rest.focus.len() != 1
            || rest.focus[0] != instance
            || rest.qualifying_activity == Some(false)
            || rest
                .start_points
                .is_some_and(|n| n < self.interval.minimum_start)
            || rest.minutes.is_some_and(|n| n < self.interval.minutes)
        {
            return Some(("blocked", "interval"));
        }
        if rest.interruptions.is_none()
            || rest.start_points.is_none()
            || rest.minutes.is_none()
            || rest.qualifying_activity.is_none()
        {
            return Some(("unknown", "interval"));
        }
        if !begin {
            return Some(("end", "release"));
        }
        match (rest.contact, rest.used_for_inspection) {
            (Some(true), Some(false)) => Some(("begin", "begin")),
            (Some(false), _) | (_, Some(true)) => Some(("blocked", "begin")),
            _ => Some(("unknown", "begin")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (Lifecycle, Request) {
        let policy=serde_json::from_value(json!({"interval":{"minutes":8,"minimum_start":3,"interruptions":["storm"]},"clock":"watch","end":{"replacement":"oath","separation":{"over_feet":5,"at_least_minutes":10}},"bindings":{},"domain":"order","sources":{}})).unwrap();
        let q=serde_json::from_value(json!({"intent":"begin","snapshot":{},"rest":{"id":"e","clock":"watch","actor":"a","focus":["i"],"minutes":8,"start_points":3,"qualifying_activity":true,"contact":true,"used_for_inspection":false,"interruptions":[]},"dead":false,"blocked":true,"separation":{"min_feet":5,"continuous_minutes":10},"replacements":[]})).unwrap();
        (policy, q)
    }
    #[test]
    fn separate_clocks_and_evidence() {
        let (p, mut q) = setup();
        let start = |q: &Request| p.decide(q, "a", "i", "available", "applies");
        assert_eq!(start(&q), Some(("begin", "begin")));
        q.rest.as_mut().unwrap().minutes = Some(7);
        assert_eq!(start(&q), Some(("blocked", "interval")));
        q.rest.as_mut().unwrap().minutes = Some(8);
        q.rest.as_mut().unwrap().contact = None;
        assert_eq!(start(&q), Some(("unknown", "begin")));
        q.rest.as_mut().unwrap().interruptions = Some(vec!["storm".into()]);
        assert_eq!(start(&q), Some(("blocked", "interrupt")));
        assert!(p.decide(&q, "b", "i", "available", "applies").is_none());
    }
    #[test]
    fn release_does_not_suppress_mandatory_ends() {
        let (p, mut q) = setup();
        q.intent = Intent::Release;
        let release = |q: &Request| p.decide(q, "a", "i", "already_active", "applies");
        assert_eq!(release(&q), Some(("blocked", "block")));
        q.blocked = None;
        assert_eq!(release(&q), Some(("unknown", "block")));
        q.separation.as_mut().unwrap().min_feet = 6;
        assert_eq!(release(&q), Some(("end", "separation")));
        q.separation = None;
        q.dead = Some(true);
        assert_eq!(release(&q), Some(("end", "death")));
        q.dead = None;
        assert_eq!(release(&q), Some(("unknown", "terminate")));
    }
}
