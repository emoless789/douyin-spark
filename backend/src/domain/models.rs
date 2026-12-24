use serde::{Deserialize, Serialize};

/// Account profile returned to the client (`AppState.user`).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct User {
    pub name: String,
    pub email: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Prefs {
    pub notify_failure: bool,
    pub notify_summary: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            notify_failure: true,
            notify_summary: true,
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DouyinAccount {
    pub nickname: String,
    pub douyin_id: String,
    pub method: String,
    pub connected_at: i64,
    /// Simulated connection (no Douyin cookies stored; sends succeed locally).
    #[serde(default)]
    pub is_demo: bool,
    /// Douyin profile avatar URL, when the account-info call returned one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Spark {
    pub id: String,
    pub name: String,
    pub douyin_id: String,
    pub tone: String,
    /// 火花 streak in days, refreshed from the Douyin chat list for real contacts.
    pub streak: i64,
    /// Douyin profile picture of the contact, refreshed with the streak.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    /// Douyin IM conversation id (`0:1:<uid>:<uid>` or group id). Only set for
    /// contacts that can receive real messages; seeded contacts leave it empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    /// IM short id of the bound conversation (decimal string; > 2^53).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_short_id: Option<String>,
    /// 1 = direct chat, 2 = group chat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_type: Option<u8>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    pub spark_id: String,
    /// 24-hour `HH:mm` in the server's local timezone.
    pub time: String,
    /// Day indexes, 0 = Sunday (matches JavaScript `Date#getDay`).
    pub days: Vec<u8>,
    pub messages: Vec<String>,
    pub enabled: bool,
    pub next_index: usize,
    pub created_at: i64,
    /// Only slots strictly after this instant can fire, so re-enabling or
    /// editing never sends retroactively.
    pub enabled_at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Delivery {
    pub id: String,
    pub schedule_id: String,
    pub spark_id: String,
    pub message: String,
    /// `sent` or `failed`.
    pub status: String,
    pub scheduled_for: i64,
    pub sent_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Everything persisted in `users.state_json`.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceData {
    #[serde(default)]
    pub douyin: Option<DouyinAccount>,
    #[serde(default)]
    pub sparks: Vec<Spark>,
    #[serde(default)]
    pub schedules: Vec<Schedule>,
    #[serde(default)]
    pub history: Vec<Delivery>,
    #[serde(default)]
    pub prefs: Prefs,
    #[serde(default)]
    pub started_at: i64,
}

/// Full workspace payload returned by every workspace/auth mutation.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceView {
    pub user: User,
    #[serde(flatten)]
    pub data: WorkspaceData,
}

impl WorkspaceData {
    /// Drops contacts that are not bound to a real Douyin conversation (the
    /// seeded demo friends) together with their plans and delivery records.
    /// Returns how many contacts were removed.
    pub fn prune_unbound_sparks(&mut self) -> usize {
        let before = self.sparks.len();
        let kept: std::collections::HashSet<String> = self
            .sparks
            .iter()
            .filter(|s| s.conversation_id.is_some())
            .map(|s| s.id.clone())
            .collect();
        self.sparks.retain(|s| kept.contains(&s.id));
        self.schedules.retain(|s| kept.contains(&s.spark_id));
        self.history.retain(|d| kept.contains(&d.spark_id));
        before - self.sparks.len()
    }

    pub fn message_for(&self, schedule: &Schedule, index: Option<usize>) -> Option<String> {
        if schedule.messages.is_empty() {
            return None;
        }
        let idx = index.unwrap_or(schedule.next_index);
        let len = schedule.messages.len();
        Some(schedule.messages[idx % len].clone())
    }
}

pub fn message_at(schedule: &Schedule) -> Option<String> {
    if schedule.messages.is_empty() {
        return None;
    }
    let len = schedule.messages.len();
    Some(schedule.messages[schedule.next_index % len].clone())
}

pub const TONES: &[&str] = &["moss", "sky", "clay", "plum", "teal", "stone"];
pub const METHODS: &[&str] = &["qr", "password", "sms"];

#[cfg(test)]
mod tests {
    use super::*;

    fn spark(id: &str, conversation: Option<&str>) -> Spark {
        Spark {
            id: id.to_string(),
            name: id.to_string(),
            douyin_id: String::new(),
            tone: "moss".to_string(),
            streak: 5,
            avatar: None,
            conversation_id: conversation.map(str::to_string),
            conversation_short_id: None,
            conversation_type: None,
        }
    }

    fn plan(id: &str, spark_id: &str) -> Schedule {
        Schedule {
            id: id.to_string(),
            spark_id: spark_id.to_string(),
            time: "08:00".to_string(),
            days: vec![0],
            messages: vec!["hi".to_string()],
            enabled: true,
            next_index: 0,
            created_at: 0,
            enabled_at: 0,
        }
    }

    #[test]
    fn prune_keeps_only_real_contacts_and_their_plans_and_history() {
        let mut ws = WorkspaceData {
            sparks: vec![spark("demo", None), spark("real", Some("0:1:1:2"))],
            schedules: vec![plan("p-demo", "demo"), plan("p-real", "real")],
            history: vec![
                Delivery {
                    id: "h-demo".into(),
                    schedule_id: "p-demo".into(),
                    spark_id: "demo".into(),
                    message: "x".into(),
                    status: "sent".into(),
                    scheduled_for: 0,
                    sent_at: 0,
                    error: None,
                },
                Delivery {
                    id: "h-real".into(),
                    schedule_id: "p-real".into(),
                    spark_id: "real".into(),
                    message: "y".into(),
                    status: "sent".into(),
                    scheduled_for: 0,
                    sent_at: 0,
                    error: None,
                },
            ],
            ..Default::default()
        };
        assert_eq!(ws.prune_unbound_sparks(), 1);
        assert_eq!(ws.sparks.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["real"]);
        assert_eq!(ws.schedules.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["p-real"]);
        assert_eq!(ws.history.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(), ["h-real"]);
    }
}
