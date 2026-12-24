//! Initial workspace for a newly registered account. Accounts start empty:
//! no sample friends, plans or history.

use crate::domain::models::{Prefs, WorkspaceData};

pub fn empty_workspace(now: i64) -> WorkspaceData {
    WorkspaceData {
        douyin: None,
        sparks: Vec::new(),
        schedules: Vec::new(),
        history: Vec::new(),
        prefs: Prefs::default(),
        started_at: now,
    }
}
