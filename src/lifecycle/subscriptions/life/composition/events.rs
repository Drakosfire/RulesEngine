//! Elapsed combat rounds may contain several ordered events. A repeated
//! event identity is never another subscription opportunity.
use super::*;

pub(super) struct Cursor {
    at: u32,
    seen: Set<String>,
}

impl Cursor {
    pub fn new(start: u32) -> Self {
        Self {
            at: start,
            seen: Set::new(),
        }
    }
    pub fn observe(&mut self, event: &Value) -> Result<u32> {
        let tick = num(&event["tick"])?;
        check(tick >= self.at && self.seen.insert(key(&event["id"])?.to_owned()))?;
        self.at = tick;
        Ok(tick)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn boundaries_do_not_repeat_or_go_backwards() {
        let mut c = Cursor::new(4);
        for (tick, id, ok) in [
            (4, "a", true),
            (4, "b", true),
            (5, "a", false),
            (3, "c", false),
            (5, "c", true),
        ] {
            assert_eq!(c.observe(&json!({"tick":tick,"id":id})).is_ok(), ok);
        }
    }
}
