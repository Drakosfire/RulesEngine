//! Ordered fictional occurrences. Reconstruct from a qualified snapshot on every retry.
use super::*;
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct History {
    actor: Actor,
    state: State,
    events: Vec<Occurrence>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Occurrence {
    tick: u64,
    event: Action,
}
#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
enum Action {
    Start {
        owner: String,
    },
    Save {
        id: String,
        natural: u32,
        total: i32,
    },
    Medicine {
        action: String,
        ability: String,
        skill: String,
        total: i32,
    },
    Healing {
        amount: u32,
    },
    MaximumZero,
    Temporary {
        offer: u32,
        take: bool,
    },
    FinishLongRest,
    Recovery {
        hours: u32,
    },
    Elapse {
        hours: u32,
    },
    Damage {
        kind: String,
        incoming: u32,
        choices: Choices,
    },
}
impl Mechanics {
    fn save(&self, a: &mut Actor, s: &mut State, face: u32, total: i32) -> Result<()> {
        if !(1..=self.faces.recovery).contains(&face) {
            return Err(InvalidRequest);
        }
        if face == self.faces.recovery {
            s.hp = self.natural.natural_twenty_hp.min(s.maximum);
            a.reset(false)
        } else if face == self.faces.failure {
            a.fail(self.natural.natural_one_failures, self)
        } else if total >= self.saves.success_at {
            a.successes += 1;
            if a.successes >= self.saves.successes_to_stabilize {
                a.reset(true)
            }
        } else {
            a.fail(1, self)
        }
        Ok(())
    }
}
impl Life {
    pub fn replay(&self, policy: &Policy, history: History) -> Result<Value> {
        let History {
            actor: mut a,
            state: mut s,
            events,
        } = history;
        if self.allocation != policy.digest || events.len() > 4096 || s.target.trim().is_empty() {
            return Err(InvalidRequest);
        }
        let r = &self.rules;
        a.check(s.hp, s.maximum, r)?;
        let mut context = hex_sha256(json!([self.digest, a, s]).to_string().as_bytes());
        let mut pending: Option<String> = None;
        let mut tick = 0;
        let mut hold = None;
        let mut trace = vec![];
        for item in events {
            if item.tick <= tick || hold.is_some() {
                return Err(InvalidRequest);
            }
            tick = item.tick;
            context = hex_sha256(json!([context, item]).to_string().as_bytes());
            let mut drop_held = false;
            let mut healing = None;
            let mut damage = None;
            match item.event {
                Action::Start { owner } => {
                    if pending.is_some() || owner.trim().is_empty() {
                        return Err(InvalidRequest);
                    }
                    if owner == s.target && s.hp == 0 && !a.stable && !a.dead {
                        pending = Some(context.clone())
                    }
                }
                Action::Save { id, natural, total } => {
                    if pending.take() != Some(id) {
                        return Err(InvalidRequest);
                    }
                    r.save(&mut a, &mut s, natural, total)?;
                }
                _ if a.dead => return Err(InvalidRequest),
                Action::Medicine {
                    action,
                    ability,
                    skill,
                    total,
                } => {
                    if s.hp != 0
                        || action != r.aid.action
                        || ability != r.aid.ability
                        || skill != r.aid.skill
                    {
                        return Err(InvalidRequest);
                    }
                    if !a.stable && total >= r.aid.dc {
                        a.reset(true)
                    }
                }
                Action::Healing { amount } => {
                    let restored = restored_hp(s.hp, s.maximum, amount);
                    s.hp += restored;
                    if restored > 0 {
                        a.reset(false)
                    }
                    healing = Some(json!({"restored":restored,"lost":amount-restored,"hp":s.hp}));
                }
                Action::MaximumZero => {
                    s.maximum = r.lethal_max;
                    s.hp = 0;
                    a.die("maximum_hp_zero")
                }
                Action::Temporary { offer, take } => {
                    if take {
                        s.temporary = offer
                    }
                }
                Action::FinishLongRest => s.temporary = 0,
                Action::Recovery { hours } => {
                    if !a.stable || a.timer.is_some() || !(1..=r.hours_die).contains(&hours) {
                        return Err(InvalidRequest);
                    }
                    a.timer = Some(hours);
                }
                Action::Elapse { hours } => {
                    let left = a.timer.ok_or(InvalidRequest)?;
                    if hours >= left {
                        s.hp = r.recovery_hp.min(s.maximum);
                        a.reset(false)
                    } else {
                        a.timer = Some(left - hours)
                    }
                }
                Action::Damage {
                    kind,
                    incoming,
                    choices,
                } => {
                    let hit = policy.allocate(s, &kind, incoming)?;
                    hold = r.apply(&mut a, &hit, choices)?;
                    drop_held = hit.dropped
                        && !a.dead
                        && a.other_unconscious.is_empty()
                        && r.consequences["drop_held"] == true;
                    damage = Some(json!(hit));
                    s = hit.before;
                    s.hp = hit.hp as u32;
                    s.temporary = hit.temporary as u32;
                }
            }
            if s.hp > 0 || a.stable || a.dead {
                pending = None
            }
            let view = a.view(s.hp, s.maximum, s.temporary, r);
            trace.push(json!({"tick":tick,"actor":view,"allocation":damage,"drop_held":drop_held,"healing":healing,"pending":pending,"hold":hold}));
        }
        let prompt = pending
            .map(|id| json!({"id":id,"actor":s.target,"trigger":r.turn,"kind":"death_save"}));
        Ok(
            json!({"policy":self.digest,"settled":prompt.is_none() && hold.is_none(),"prompt":prompt,"hold":hold,"trace":trace,"actor":a.view(s.hp,s.maximum,s.temporary,r)}),
        )
    }
}
