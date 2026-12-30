//! Initial user state for a newly registered account. Accounts start empty:
//! no sample friends, plans or history.

use crate::domain::models::{Prefs, UserState};

pub fn empty_state(now: i64) -> UserState {
    UserState {
        douyin: None,
        sparks: Vec::new(),
        schedules: Vec::new(),
        history: Vec::new(),
        prefs: Prefs::default(),
        started_at: now,
    }
}
