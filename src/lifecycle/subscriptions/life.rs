//! Independent actor state. The zero-HP grant must outlive the spell it ends.
pub mod applicability;
use super::*;
#[cfg(feature = "controls")]
pub mod composition;
mod timeline;

pub(crate) fn restored_hp(current: u32, maximum: u32, amount: u32) -> u32 {
    amount.min(maximum.saturating_sub(current))
}
pub use timeline::History;

#[derive(Deserialize)]
struct Saves {
    failures_to_die: u32,
    successes_to_stabilize: u32,
    success_at: i32,
}
#[derive(Deserialize)]
struct Natural {
    natural_one_failures: u32,
    natural_twenty_hp: u32,
}
#[derive(Deserialize)]
struct Faces {
    failure: u32,
    recovery: u32,
}
#[derive(Deserialize)]
struct AtZero {
    critical_failures: u32,
    ordinary_failures: u32,
}
#[derive(Deserialize)]
struct Aid {
    action: String,
    ability: String,
    skill: String,
    dc: i32,
}
#[derive(Deserialize)]
struct Mechanics {
    turn: String,
    lethal_max: u32,
    at_zero: AtZero,
    saves: Saves,
    natural: Natural,
    faces: Faces,
    aid: Aid,
    hours_die: u32,
    recovery_hp: u32,
    condition: String,
    consequences: Value,
}
pub struct Life {
    allocation: String,
    digest: String,
    rules: Mechanics,
}
pub fn admit(raw: &str, sub: &Subscription) -> Result<Life> {
    let a = parsed_and_verified(raw, &include!("life.in"))?;
    let step = &a.body["decision"]["routes"][0]["steps"][0];
    if step["op"] != "life_after_allocation"
        || step["subscription"] != sub.digest
        || a.body["ruleset_id"] != sub.ruleset
    {
        return Err(InvalidArtifact);
    }
    Ok(Life {
        allocation: sub.rules.allocation.clone(),
        digest: a.artifact_digest,
        rules: serde_json::from_value(step["rules"].clone()).map_err(|_| InvalidArtifact)?,
    })
}
#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum Scope {
    Character,
    Monster,
    MonsterAsCharacter,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Actor {
    scope: Scope,
    #[serde(default)]
    stable: bool,
    #[serde(default)]
    dead: bool,
    #[serde(default)]
    successes: u32,
    #[serde(default)]
    failures: u32,
    #[serde(default)]
    other_unconscious: Set<String>,
    #[serde(default)]
    prone: bool,
    #[serde(skip)]
    cause: Option<&'static str>,
    #[serde(skip)]
    timer: Option<u32>,
}
impl Actor {
    fn check(&mut self, hp: u32, max: u32, r: &Mechanics) -> Result<()> {
        if hp > max
            || max == 0
            || (hp > 0 && (self.dead || self.stable))
            || self.stable && self.dead
            || (hp > 0 || self.stable) && (self.successes != 0 || self.failures != 0)
            || self.successes >= r.saves.successes_to_stabilize
            || self.failures >= r.saves.failures_to_die
            || self
                .other_unconscious
                .iter()
                .any(|s| s.trim().is_empty() || s == "zero_hp")
        {
            return Err(InvalidRequest);
        }
        if hp == 0 && self.scope == Scope::Monster {
            self.die("monster_default");
        }
        self.prone |= (hp == 0 && !self.dead) || !self.other_unconscious.is_empty();
        Ok(())
    }
    fn die(&mut self, cause: &'static str) {
        self.dead = true;
        self.stable = false;
        self.timer = None;
        self.cause = Some(cause);
    }
    fn reset(&mut self, stable: bool) {
        self.stable = stable;
        self.successes = 0;
        self.failures = 0;
        self.timer = None;
    }
    fn fail(&mut self, n: u32, r: &Mechanics) {
        self.stable = false;
        self.timer = None;
        self.failures += n;
        if self.failures >= r.saves.failures_to_die {
            self.die("failures")
        }
    }
    fn view(&self, hp: u32, max: u32, temp: u32, r: &Mechanics) -> Value {
        let state = if self.dead {
            "dead"
        } else if hp > 0 {
            "alive"
        } else if self.stable {
            "stable"
        } else {
            "dying"
        };
        let mut sources = self.other_unconscious.clone();
        if hp == 0 && !self.dead {
            sources.insert("zero_hp".into());
        }
        let active = !self.dead && !sources.is_empty();
        let mut consequences = r.consequences.clone();
        consequences
            .as_object_mut()
            .expect("verified consequences")
            .remove("drop_held");
        json!({"state":state,"cause":self.cause,"hp":hp,"maximum":max,"temporary":temp,
            "successes":self.successes,"failures":self.failures,"stable":self.stable,"dead":self.dead,
            "prone":self.prone,"condition":active.then_some(&r.condition),"sources":sources,"incapacitated":active,
            "consequences":active.then_some(consequences),"hours_remaining":self.timer})
    }
}
#[derive(Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
struct Choices {
    #[serde(default)]
    critical: bool,
    #[serde(default)]
    rulings: Map<String, String>,
}
const TRIGGER: &str = "fully_absorbed_damage_trigger";
const BASIS: &str = "lethal_threshold_damage_basis";

impl Mechanics {
    // Resolve trigger before lethal basis. A ruling may make the second question moot.
    fn apply(&self, a: &mut Actor, h: &Allocation, mut c: Choices) -> Result<Option<&'static str>> {
        if a.dead {
            return Err(InvalidRequest);
        }
        let max = u64::from(h.before.maximum);
        if h.dropped {
            if a.scope == Scope::Monster {
                a.die("monster_default")
            } else if h.excess >= max {
                a.die("massive_damage")
            } else {
                a.prone = true;
            }
        } else if h.already_zero_hit {
            let mut triggered = true;
            let mut amount = h.taken;
            for key in [TRIGGER, BASIS] {
                if !triggered {
                    break;
                }
                if let Some(options) = h.holds.get(key) {
                    let Some(value) = c.rulings.remove(key) else {
                        if !c.rulings.is_empty() {
                            return Err(InvalidRequest);
                        }
                        return Ok(Some(key));
                    };
                    if !options.contains(&value) {
                        return Err(InvalidRequest);
                    }
                    if key == TRIGGER {
                        triggered = value == "damage_taken"
                    } else if value == "after_temporary_hp" {
                        amount = h.excess
                    }
                }
            }
            if triggered {
                a.fail(
                    if c.critical {
                        self.at_zero.critical_failures
                    } else {
                        self.at_zero.ordinary_failures
                    },
                    self,
                );
                if amount >= max {
                    a.die("massive_damage")
                }
            }
        }
        if !c.rulings.is_empty() {
            return Err(InvalidRequest);
        }
        if h.reason == "numeric_zero" && h.hp == 0 {
            return Ok(Some("zero_adjusted_damage_trigger"));
        }
        Ok(None)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaximumLoss {
    source: String,
    state: State,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Batch {
    request: Request,
    actors: Map<String, Actor>,
    #[serde(default)]
    rulings: Map<String, Map<String, String>>,
    hit: Option<Fixture>,
    maximum_zero: Option<MaximumLoss>,
    cast: Option<damage::Cast>,
    states: Option<Vec<State>>,
    #[serde(default)]
    critical: bool,
}

impl Life {
    /// Combine a simultaneous spell or fixture hit with existing cast dispatch.
    pub fn resolve(
        &self,
        sub: &Subscription,
        policy: &Policy,
        damage: Option<&damage::Program>,
        effects: &[Program],
        batch: Batch,
    ) -> Result<Value> {
        let Batch {
            mut request,
            mut actors,
            mut rulings,
            hit,
            maximum_zero,
            cast,
            states,
            critical,
        } = batch;
        if !request.terminal.is_empty() {
            return Err(InvalidRequest);
        }
        if let Some(MaximumLoss { source, state }) = maximum_zero {
            if hit.is_some()
                || cast.is_some()
                || states.is_some()
                || damage.is_some()
                || critical
                || !rulings.is_empty()
                || actors.len() != 1
                || state.target.trim().is_empty()
            {
                return Err(InvalidRequest);
            }
            let mut a = actors.remove(&state.target).ok_or(InvalidRequest)?;
            a.check(state.hp, state.maximum, &self.rules)?;
            if a.dead {
                return Err(InvalidRequest);
            }
            a.die("maximum_hp_zero");
            let mut out = sub.dispatch(
                policy,
                effects,
                request,
                &source,
                &Map::new(),
                Some(&state.target),
            )?;
            out["life"] =
                json!({(state.target):a.view(0,self.rules.lethal_max,state.temporary,&self.rules)});
            out["policy"] = json!(self.digest);
            return Ok(out);
        }
        let (source, mut hits, allocation) = match (hit, cast, states, damage) {
            (Some(f), None, None, None) => {
                let h = policy.allocate(f.state, &f.kind, f.incoming)?;
                let hits = Map::from([(h.actor().to_owned(), h)]);
                let data = json!({"targets":hits});
                (f.source, hits, data)
            }
            (None, Some(c), Some(s), Some(program)) if !critical => {
                let result = policy.resolve(program, c, s, &mut request.ledger.clone())?;
                let data = json!(result);
                (result.save.cast, result.targets, data)
            }
            _ => return Err(InvalidRequest),
        };
        if actors.len() != hits.len() {
            return Err(InvalidRequest);
        }
        let mut life = Map::new();
        for (id, h) in &mut hits {
            let mut a = actors.remove(id).ok_or(InvalidRequest)?;
            a.check(h.before.hp, h.before.maximum, &self.rules)?;
            if (h.before.hp == 0 || !a.other_unconscious.is_empty())
                && request.effects.iter().any(|e| e.owner == *id)
            {
                return Err(InvalidRequest);
            }
            let hold = self.rules.apply(
                &mut a,
                h,
                Choices {
                    critical,
                    rulings: rulings.remove(id).unwrap_or_default(),
                },
            )?;
            h.holds.retain(|k, _| Some(k.as_str()) == hold);
            if hold == Some("zero_adjusted_damage_trigger") {
                h.holds
                    .insert("zero_adjusted_damage_trigger".into(), vec![]);
            }
            if h.dropped {
                request.terminal.insert(
                    id.clone(),
                    if a.dead {
                        Terminal::Dead
                    } else {
                        Terminal::UnconsciousAtZero
                    },
                );
            }
            let mut v = a.view(
                h.hp as u32,
                h.before.maximum,
                h.temporary as u32,
                &self.rules,
            );
            v["drop_held"] = json!(
                h.dropped
                    && !a.dead
                    && a.other_unconscious.is_empty()
                    && self.rules.consequences["drop_held"] == true
            );
            v["hold"] = json!(hold);
            life.insert(id.clone(), v);
        }
        if !rulings.is_empty() {
            return Err(InvalidRequest);
        }
        let mut out = sub.dispatch(policy, effects, request, &source, &hits, None)?;
        out["allocation"] = allocation;
        out["life"] = json!(life);
        out["policy"] = json!(self.digest);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_sources_survive_recovery() {
        let mut a: Actor = serde_json::from_value(
            json!({"scope":"character","other_unconscious":["spell"],"prone":true,"failures":2}),
        )
        .unwrap();
        a.reset(false);
        assert!(a.prone && a.other_unconscious.contains("spell"));
        assert_eq!((a.successes, a.failures), (0, 0));
    }
    #[test]
    fn threshold_uses_compiled_counts() {
        let rules = Mechanics {
            turn: String::new(),
            lethal_max: 0,
            at_zero: AtZero {
                critical_failures: 2,
                ordinary_failures: 1,
            },
            saves: Saves {
                failures_to_die: 4,
                successes_to_stabilize: 2,
                success_at: 11,
            },
            natural: Natural {
                natural_one_failures: 2,
                natural_twenty_hp: 1,
            },
            faces: Faces {
                failure: 1,
                recovery: 20,
            },
            aid: Aid {
                action: String::new(),
                ability: String::new(),
                skill: String::new(),
                dc: 9,
            },
            hours_die: 6,
            recovery_hp: 1,
            condition: String::new(),
            consequences: Value::Null,
        };
        let mut a: Actor =
            serde_json::from_value(json!({"scope":"character","failures":2})).unwrap();
        a.fail(1, &rules);
        assert!(!a.dead);
        a.fail(1, &rules);
        assert!(a.dead)
    }
}
