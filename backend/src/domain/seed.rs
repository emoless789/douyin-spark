//! Demo workspace seed ported from the frontend prototype (`src/lib/seed.ts`).
//! Only demo accounts are seeded; real accounts start empty.

use crate::domain::models::{Delivery, DouyinAccount, Prefs, Schedule, Spark, WorkspaceData};
use crate::domain::time_util::{date_key_local, local_to_ms, parse_time};
use chrono::{Duration, Local, TimeZone};

const DAY_MS: i64 = 86_400_000;

const SEED_ERR_SESSION_EXPIRED_ZH: &str = "抖音登录态已失效，请重新连接账号";
const SEED_ERR_SESSION_EXPIRED_EN: &str = "Douyin session expired. Please reconnect your account.";

struct SeedScheduleMessages {
    chenyu: [&'static str; 4],
    zhouzhou: [&'static str; 4],
    ali: [&'static str; 4],
    xiaoman: [&'static str; 4],
    beibei: [&'static str; 3],
}

const MESSAGES_ZH: SeedScheduleMessages = SeedScheduleMessages {
    chenyu: [
        "早呀，今天也顺顺利利。",
        "刚看到一朵很像你的云，拍给你看。",
        "今天忙完记得早点吃饭。",
        "晚安，明天也继续把火花续上。",
    ],
    zhouzhou: [
        "午饭吃了没？别又随便对付。",
        "今天有没有发生什么好玩的事？",
        "路过那家奶茶店，又想起你上次点错单。",
        "下班了吗？今天也辛苦啦。",
    ],
    ali: [
        "今天降温，出门记得多穿一件。",
        "刚刚听到一首歌，前奏一响就想到你。",
        "今天的晚霞很好看，你那边呢？",
        "明天见，晚安。",
    ],
    xiaoman: [
        "在干嘛呀，今天过得怎么样？",
        "刷到一个超好笑的视频，等你上线分享给你。",
        "今晚也要早点睡，别熬太晚。",
        "晚安，明天继续聊天。",
    ],
    beibei: [
        "周末要不要一起去逛那家新开的店？",
        "看到一只超可爱的猫，像你头像。",
        "今天风好大，你那边呢？",
    ],
};

const MESSAGES_EN: SeedScheduleMessages = SeedScheduleMessages {
    chenyu: [
        "Morning! Hope today goes smoothly.",
        "Just saw a cloud that looks like you — sending you a photo.",
        "Don't forget to eat early after you're done today.",
        "Good night — let's keep the streak going tomorrow.",
    ],
    zhouzhou: [
        "Had lunch yet? Don't just grab something random again.",
        "Anything fun happen today?",
        "Walked past that milk tea shop and remembered your mix-up last time.",
        "Off work yet? You worked hard today.",
    ],
    ali: [
        "It's getting colder today — wear an extra layer.",
        "Heard a song just now and thought of you the moment the intro played.",
        "The sunset is gorgeous tonight. How about over there?",
        "See you tomorrow. Good night.",
    ],
    xiaoman: [
        "What are you up to? How was your day?",
        "Found a hilarious video — I'll share it when you're online.",
        "Get to bed early tonight, don't stay up too late.",
        "Good night, let's talk again tomorrow.",
    ],
    beibei: [
        "Want to check out that new shop together this weekend?",
        "Saw an adorable cat that looks just like your profile picture.",
        "It's so windy today. How about over there?",
    ],
};

fn messages_for(locale: &str) -> &'static SeedScheduleMessages {
    if locale == "en" { &MESSAGES_EN } else { &MESSAGES_ZH }
}

fn slot_on(base_ms: i64, day_offset: i64, time: &str) -> i64 {
    let base = Local
        .timestamp_millis_opt(base_ms)
        .single()
        .unwrap_or_else(Local::now);
    let date = base.date_naive() + Duration::days(day_offset);
    let (h, m) = parse_time(time).unwrap_or((0, 0));
    let naive = date.and_hms_opt(h, m, 0).unwrap_or_else(|| {
        date.and_hms_opt(0, 0, 0)
            .expect("midnight is always a valid naive time")
    });
    local_to_ms(naive)
}

struct Slots<'a> {
    id: &'static str,
    tone: &'static str,
    streak: i64,
    schedule_id: &'static str,
    time: &'static str,
    enabled: bool,
    enabled_offset_days: i64,
    messages: &'a [&'static str],
}

fn slot_defs<'a>(msgs: &'a SeedScheduleMessages) -> [Slots<'a>; 5] {
    [
        Slots {
            id: "spark-chenyu",
            tone: "moss",
            streak: 231,
            schedule_id: "schedule-chenyu",
            time: "08:20",
            enabled: true,
            enabled_offset_days: 0,
            messages: &msgs.chenyu,
        },
        Slots {
            id: "spark-zhouzhou",
            tone: "sky",
            streak: 128,
            schedule_id: "schedule-zhouzhou",
            time: "12:30",
            enabled: true,
            enabled_offset_days: 0,
            messages: &msgs.zhouzhou,
        },
        Slots {
            id: "spark-ali",
            tone: "clay",
            streak: 96,
            schedule_id: "schedule-ali",
            time: "18:40",
            enabled: true,
            enabled_offset_days: 0,
            messages: &msgs.ali,
        },
        Slots {
            id: "spark-xiaoman",
            tone: "plum",
            streak: 54,
            schedule_id: "schedule-xiaoman",
            time: "21:30",
            enabled: true,
            enabled_offset_days: 0,
            messages: &msgs.xiaoman,
        },
        Slots {
            id: "spark-beibei",
            tone: "teal",
            streak: 17,
            schedule_id: "schedule-beibei",
            time: "22:10",
            enabled: false,
            enabled_offset_days: -3,
            messages: &msgs.beibei,
        },
    ]
}

fn names_for(locale: &str) -> [(&'static str, &'static str); 5] {
    if locale == "en" {
        [
            ("Chen Yu", "dy_cy_1027"),
            ("Zhou Zhou", "dy_zz_0412"),
            ("A Li", "dy_ali_0903"),
            ("Xiao Man", "dy_xm_1120"),
            ("Bei Bei", "dy_bb_0621"),
        ]
    } else {
        [
            ("陈屿", "dy_cy_1027"),
            ("周周", "dy_zz_0412"),
            ("阿梨", "dy_ali_0903"),
            ("小满", "dy_xm_1120"),
            ("北北", "dy_bb_0621"),
        ]
    }
}

/// The prototype seed: 5 friends, 4 enabled plans, 1 paused plan and recent
/// history including one failed delivery two days ago.
pub fn seeded_workspace(locale: &str, now: i64) -> WorkspaceData {
    let started_at = now - 127 * DAY_MS;
    let msgs = messages_for(locale);
    let defs = slot_defs(msgs);
    let names = names_for(locale);

    let sparks: Vec<Spark> = defs
        .iter()
        .enumerate()
        .map(|(index, def)| Spark {
            id: def.id.to_string(),
            name: names[index].0.to_string(),
            douyin_id: names[index].1.to_string(),
            tone: def.tone.to_string(),
            streak: def.streak,
            avatar: None,
            conversation_id: None,
            conversation_short_id: None,
            conversation_type: None,
        })
        .collect();

    let mut schedules: Vec<Schedule> = defs
        .iter()
        .map(|def| Schedule {
            id: def.schedule_id.to_string(),
            spark_id: def.id.to_string(),
            time: def.time.to_string(),
            days: vec![0, 1, 2, 3, 4, 5, 6],
            messages: def.messages.iter().map(|m| (*m).to_string()).collect(),
            enabled: def.enabled,
            next_index: 0,
            created_at: started_at,
            enabled_at: started_at + def.enabled_offset_days * DAY_MS,
        })
        .collect();

    let error_text = if locale == "en" {
        SEED_ERR_SESSION_EXPIRED_EN
    } else {
        SEED_ERR_SESSION_EXPIRED_ZH
    };

    let mut history: Vec<Delivery> = Vec::new();
    let mut counters = vec![0usize; schedules.len()];

    for offset in -5..=0 {
        for (schedule_index, schedule) in schedules.iter().enumerate() {
            if !schedule.enabled {
                continue;
            }
            let slot = slot_on(now, offset, &schedule.time);
            if offset == 0 && slot > now {
                continue;
            }
            let send_index = counters[schedule_index];
            counters[schedule_index] += 1;
            let len = schedule.messages.len();
            let message = schedule.messages[(send_index + schedule_index) % len].clone();
            let failed = offset == -2 && schedule.id == "schedule-ali";
            history.push(Delivery {
                id: format!(
                    "delivery-{}-{}",
                    schedule.id,
                    date_key_local(slot)
                ),
                schedule_id: schedule.id.clone(),
                spark_id: schedule.spark_id.clone(),
                message,
                status: if failed { "failed" } else { "sent" }.to_string(),
                scheduled_for: slot,
                sent_at: slot + if failed { 1_600 } else { 900 },
                error: if failed { Some(error_text.to_string()) } else { None },
            });
        }
    }

    for (schedule_index, schedule) in schedules.iter_mut().enumerate() {
        let len = schedule.messages.len();
        schedule.next_index = (counters[schedule_index] + schedule_index) % len;
    }

    history.sort_by(|a, b| b.sent_at.cmp(&a.sent_at));

    WorkspaceData {
        douyin: None,
        sparks,
        schedules,
        history,
        prefs: Prefs::default(),
        started_at,
    }
}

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

pub fn demo_nickname(locale: &str) -> &'static str {
    if locale == "en" {
        "Summer Night Breeze"
    } else {
        "夏夜晚风"
    }
}

pub fn demo_account(locale: &str, connected_at: i64) -> DouyinAccount {
    DouyinAccount {
        nickname: demo_nickname(locale).to_string(),
        douyin_id: "dy_0827_XW".to_string(),
        method: "qr".to_string(),
        connected_at,
        is_demo: true,
        avatar: None,
    }
}

pub fn demo_workspace(locale: &str, now: i64) -> WorkspaceData {
    let mut ws = seeded_workspace(locale, now);
    ws.douyin = Some(demo_account(locale, now));
    ws
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seed_has_expected_shape() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 23, 20, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let ws = seeded_workspace("zh", now);
        assert_eq!(ws.sparks.len(), 5);
        assert_eq!(ws.schedules.len(), 5);
        assert_eq!(ws.schedules.iter().filter(|s| s.enabled).count(), 4);
        assert_eq!(ws.sparks[0].name, "陈屿");
        assert_eq!(ws.schedules[4].enabled, false);
        // 5 full days * 4 schedules + today's 4 slots (08:20, 12:30, 18:40 done; 21:30 pending at 20:00)
        assert_eq!(ws.history.len(), 23);
        assert_eq!(ws.history.iter().filter(|d| d.status == "failed").count(), 1);
        assert!(ws.history.windows(2).all(|w| w[0].sent_at >= w[1].sent_at));
        assert_eq!(ws.schedules[4].next_index, 1); // (0 + 4) % 3
    }

    #[test]
    fn demo_workspace_connects_douyin() {
        let ws = demo_workspace("en", 1_800_000_000_000);
        let account = ws.douyin.expect("demo account");
        assert_eq!(account.nickname, "Summer Night Breeze");
        assert_eq!(account.method, "qr");
        assert_eq!(ws.sparks[0].name, "Chen Yu");
    }
}
