//! Observed occupancy. Turn ordinals and elapsed rounds are independent.
//! A host must supply source-bound transitions, never adjudicated triggers.
use super::*;
use std::collections::BTreeMap;

pub(super) struct Occupancy {
    cursor: events::Cursor,
    source: String,
    pub turn: u32,
    pub tick: u32,
    pub active: bool,
    pub members: BTreeMap<String, bool>,
    owner: String,
    first: bool,
    closed: bool,
    entered: Set<String>,
    saves: Set<(String, String)>,
    handled: Set<String>,
    pub expiry: u32,
}
impl Occupancy {
    pub fn new(start: u32, duration: u32, source: &str, owner: &str, turn: u32) -> Result<Self> {
        check(!source.is_empty() && !owner.is_empty() && duration > 0)?;
        Ok(Self {
            cursor: events::Cursor::new(start),
            source: source.into(),
            turn,
            tick: start,
            active: true,
            members: BTreeMap::new(),
            owner: owner.into(),
            first: false,
            closed: false,
            entered: Set::new(),
            saves: Set::new(),
            handled: Set::new(),
            expiry: start.checked_add(duration).ok_or(InvalidRequest)?,
        })
    }
    pub fn install(&mut self, who: &str, full: bool) -> Result<()> {
        check(self.active && self.members.insert(who.into(), full).is_none())
    }
    pub fn release(&mut self) {
        self.active = false;
        self.members.clear();
    }
    pub fn charge(&mut self, who: &str, step: &str) -> bool {
        self.saves.insert((who.into(), step.into()))
    }
    pub fn once(&mut self, who: &str) -> bool {
        self.handled.insert(who.into())
    }
    pub fn own(&self, who: &str) -> bool {
        who == self.owner
    }
    pub fn observe(&mut self, e: &Value) -> Result<Option<&'static str>> {
        check(e["source"] == self.source)?;
        let tick = self.cursor.observe(e)?;
        let turn = num(&e["turn"])?;
        let who = key(&e["actor"])?;
        let kind = key(&e["kind"])?;
        if turn != self.turn {
            check(turn > self.turn)?;
            self.owner = key(&e["owner"])?.into();
            self.turn = turn;
            self.first = true;
            self.closed = false;
            self.entered.clear();
            self.saves.clear();
            self.handled.clear();
        } else {
            check(tick == self.tick && e["owner"] == self.owner)?;
        }
        check(!self.closed)?;
        self.tick = tick;
        if tick >= self.expiry {
            self.release();
        }
        let start = self.first;
        self.first = false;
        if kind == "turn_start" {
            check(start && self.own(who))?;
        }
        if kind == "turn_end" {
            check(self.own(who))?;
            self.closed = true;
        }
        if !self.active {
            return Ok(None);
        }
        let inside = self.members.contains_key(who);
        Ok(match kind {
            "enter" => {
                self.install(who, e["full"].as_bool().ok_or(InvalidRequest)?)?;
                Some(if self.entered.insert(who.into()) {
                    "first_entry"
                } else {
                    "entry"
                })
            }
            "exit" => {
                check(self.members.remove(who).is_some())?;
                None
            }
            "coverage" => {
                check(inside)?;
                self.members
                    .insert(who.into(), e["full"].as_bool().ok_or(InvalidRequest)?);
                None
            }
            "move" => {
                check(inside && num(&e["feet"])? > 0)?;
                Some("travel")
            }
            "turn_start" if inside => Some("start"),
            "turn_end" if inside => Some("end"),
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn open() -> Occupancy {
        Occupancy::new(0, 2, "z", "caster", 0).unwrap()
    }
    fn e(id: u32, kind: &str, turn: u32, tick: u32) -> Value {
        json!({"turn":turn,"owner":if turn==0{"caster"}else{"a"},"tick":tick,"kind":kind,"source":"z","actor":"a","id":id.to_string(),"full":true})
    }
    #[test]
    fn first_entry_and_save_limit_belong_to_turn() {
        let mut area = open();
        assert_eq!(
            area.observe(&e(1, "enter", 0, 0)).unwrap(),
            Some("first_entry")
        );
        assert!(area.charge("a", "appearance"));
        assert!(area.charge("a", "save") && area.charge("b", "save") && !area.charge("a", "save"));
        area.observe(&e(2, "exit", 0, 0)).unwrap();
        assert_eq!(area.observe(&e(3, "enter", 0, 0)).unwrap(), Some("entry"));
        assert_eq!(
            area.observe(&e(4, "turn_start", 1, 0)).unwrap(),
            Some("start")
        );
        assert!(area.charge("a", "save") && area.once("a") && !area.once("a"));
        assert_eq!(area.observe(&e(5, "turn_end", 1, 0)).unwrap(), Some("end"));
        assert!(area.observe(&e(6, "move", 1, 0)).is_err());
    }
    #[test]
    fn no_phantom_members_or_duplicate_ticks() {
        let mut a = open();
        assert!(a.observe(&e(1, "exit", 0, 0)).is_err());
        let mut a = open();
        a.observe(&e(1, "enter", 0, 0)).unwrap();
        assert!(a.observe(&e(1, "exit", 0, 0)).is_err());
        assert!(a.observe(&e(2, "enter", 0, 0)).is_err());
        assert_eq!(a.observe(&e(3, "turn_start", 1, 2)).unwrap(), None);
        assert!(!a.active && a.members.is_empty());
        let mut wrong = e(4, "exit", 2, 2);
        wrong["source"] = json!("another");
        assert!(a.observe(&wrong).is_err());
    }
}
