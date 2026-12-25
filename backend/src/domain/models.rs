use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A Douyin built-in sticker/emoji sent as a rich IM message (msgType 5,
/// aweType 507). `sticker_id` identifies the sticker in Douyin's panel list;
/// `url` is the signed im-resource image link captured when it was picked and
/// acts as the fallback if the live list no longer resolves the id.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StickerMessage {
    pub sticker_id: String,
    pub name: String,
    pub url: String,
    /// Display dimensions reported by Douyin's sticker panel (default 100x100).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
}

/// One item in a schedule's rotation: either a plain text message or a Douyin
/// sticker. Text messages serialize as a bare string so existing stored data
/// and API payloads stay unchanged; stickers serialize as a tagged object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SparkMessage {
    Text(String),
    Sticker(StickerMessage),
}

impl SparkMessage {
    pub fn text(text: impl Into<String>) -> Self {
        Self::Text(text.into())
    }

    /// Short human-readable form used in delivery logs and admin tables.
    pub fn preview(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Sticker(sticker) => {
                if sticker.name.is_empty() {
                    "[表情]".to_string()
                } else {
                    format!("[表情] {}", sticker.name)
                }
            }
        }
    }
}

impl Serialize for SparkMessage {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Text(text) => serializer.serialize_str(text),
            Self::Sticker(sticker) => {
                #[derive(Serialize)]
                #[serde(rename_all = "camelCase")]
                struct Tagged<'a> {
                    kind: &'static str,
                    sticker_id: &'a str,
                    name: &'a str,
                    url: &'a str,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    width: Option<u32>,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    height: Option<u32>,
                }
                Tagged {
                    kind: "sticker",
                    sticker_id: &sticker.sticker_id,
                    name: &sticker.name,
                    url: &sticker.url,
                    width: sticker.width,
                    height: sticker.height,
                }
                .serialize(serializer)
            }
        }
    }
}

impl<'de> Deserialize<'de> for SparkMessage {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Wire {
            Text(String),
            Tagged(TaggedSticker),
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct TaggedSticker {
            kind: String,
            #[serde(default)]
            sticker_id: String,
            #[serde(default)]
            name: String,
            #[serde(default)]
            url: String,
            #[serde(default)]
            width: Option<u32>,
            #[serde(default)]
            height: Option<u32>,
        }
        match Wire::deserialize(deserializer)? {
            Wire::Text(text) => Ok(Self::Text(text)),
            Wire::Tagged(tagged) if tagged.kind == "sticker" => Ok(Self::Sticker(StickerMessage {
                sticker_id: tagged.sticker_id,
                name: tagged.name,
                url: tagged.url,
                width: tagged.width,
                height: tagged.height,
            })),
            Wire::Tagged(tagged) => Err(serde::de::Error::custom(format!(
                "unknown message kind: {}",
                tagged.kind
            ))),
        }
    }
}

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
    /// Douyin profile avatar URL, when the account-info call returned one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

/// Lifecycle of a Douyin 火花 (mutual daily-chat streak), as reported by the
/// chat list's `a:consecutive_chat_data` at the moment of the last sync.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SparkStatus {
    /// No spark (or it has completely expired).
    #[serde(rename = "none")]
    NoSpark,
    /// `state: 1` — both sides have chatted today; the flame is lit.
    #[serde(rename = "lit")]
    Lit,
    /// `state: 2` — the streak is still alive, but today's mutual chat has not
    /// happened yet (Douyin shows a gray flame).
    #[serde(rename = "unlit")]
    Unlit,
    /// `state: 3` with “重燃中” — broken spark being recovered.
    #[serde(rename = "rekindling")]
    Rekindling,
    /// `state: 3` with “待重燃” — broken spark waiting for both sides to start
    /// rekindling before it disappears.
    #[serde(rename = "pending")]
    Pending,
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
    /// Latest 火花 status synced from Douyin. Missing until the first sync.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spark_status: Option<SparkStatus>,
    /// Douyin's own status copy, e.g. `重燃中 1/3` or `2 天后消失`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spark_status_text: Option<String>,
    /// Unix ms when the current status window ends (typically the next local midnight).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spark_status_until: Option<i64>,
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
    pub messages: Vec<SparkMessage>,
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
    pub message: SparkMessage,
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
    /// seeded unbound friends) together with their plans and delivery records.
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

    pub fn message_for(&self, schedule: &Schedule, index: Option<usize>) -> Option<SparkMessage> {
        if schedule.messages.is_empty() {
            return None;
        }
        let idx = index.unwrap_or(schedule.next_index);
        let len = schedule.messages.len();
        Some(schedule.messages[idx % len].clone())
    }
}

pub fn message_at(schedule: &Schedule) -> Option<SparkMessage> {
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
            spark_status: None,
            spark_status_text: None,
            spark_status_until: None,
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
            messages: vec![SparkMessage::text("hi")],
            enabled: true,
            next_index: 0,
            created_at: 0,
            enabled_at: 0,
        }
    }

    #[test]
    fn prune_keeps_only_real_contacts_and_their_plans_and_history() {
        let mut ws = WorkspaceData {
            sparks: vec![spark("unbound", None), spark("real", Some("0:1:1:2"))],
            schedules: vec![plan("p-unbound", "unbound"), plan("p-real", "real")],
            history: vec![
                Delivery {
                    id: "h-unbound".into(),
                    schedule_id: "p-unbound".into(),
                    spark_id: "unbound".into(),
                    message: SparkMessage::text("x"),
                    status: "sent".into(),
                    scheduled_for: 0,
                    sent_at: 0,
                    error: None,
                },
                Delivery {
                    id: "h-real".into(),
                    schedule_id: "p-real".into(),
                    spark_id: "real".into(),
                    message: SparkMessage::text("y"),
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

    #[test]
    fn spark_message_serializes_text_as_string_and_sticker_as_tagged_object() {
        let text = SparkMessage::text("晚安");
        assert_eq!(serde_json::to_value(&text).unwrap(), serde_json::json!("晚安"));

        let sticker = SparkMessage::Sticker(StickerMessage {
            sticker_id: "9001".into(),
            name: "续火花".into(),
            url: "https://p11-sign.douyinpic.com/obj/im-resource/x".into(),
            width: None,
            height: None,
        });
        assert_eq!(
            serde_json::to_value(&sticker).unwrap(),
            serde_json::json!({
                "kind": "sticker",
                "stickerId": "9001",
                "name": "续火花",
                "url": "https://p11-sign.douyinpic.com/obj/im-resource/x"
            })
        );
        assert_eq!(sticker.preview(), "[表情] 续火花");
        assert_eq!(text.preview(), "晚安");
    }

    #[test]
    fn spark_message_deserializes_legacy_strings_and_sticker_objects() {
        let legacy: SparkMessage = serde_json::from_value(serde_json::json!("旧文案")).unwrap();
        assert_eq!(legacy, SparkMessage::Text("旧文案".into()));

        let sticker: SparkMessage = serde_json::from_value(serde_json::json!({
            "kind": "sticker",
            "stickerId": "9001",
            "name": "比心",
            "url": "https://p3-sign.douyinpic.com/obj/im-resource/y"
        }))
        .unwrap();
        assert!(matches!(sticker, SparkMessage::Sticker(ref s) if s.sticker_id == "9001"));

        let unknown = serde_json::from_value::<SparkMessage>(serde_json::json!({"kind": "video"}));
        assert!(unknown.is_err());
    }

    #[test]
    fn stored_text_messages_still_load_as_plain_strings() {
        let raw = r#"{
            "schedules": [{
                "id": "s1", "sparkId": "p1", "time": "08:00", "days": [1],
                "messages": ["旧文案", {"kind":"sticker","stickerId":"1","name":"续火花","url":"https://p11-sign.douyinpic.com/obj/im-resource/x"}],
                "enabled": true, "nextIndex": 0, "createdAt": 0, "enabledAt": 0
            }],
            "history": [{
                "id": "h1", "scheduleId": "s1", "sparkId": "p1", "message": "旧文案",
                "status": "sent", "scheduledFor": 0, "sentAt": 0
            }]
        }"#;
        let ws: WorkspaceData = serde_json::from_str(raw).unwrap();
        assert_eq!(ws.schedules[0].messages.len(), 2);
        assert_eq!(ws.schedules[0].messages[0], SparkMessage::Text("旧文案".into()));
        assert!(matches!(ws.schedules[0].messages[1], SparkMessage::Sticker(_)));
        assert_eq!(ws.history[0].message, SparkMessage::Text("旧文案".into()));
    }
}
