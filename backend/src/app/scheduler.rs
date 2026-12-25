//! Background automation loop: sends scheduled messages whose slot just passed.
//! Slots missed while the server was down or while disconnected are never sent
//! retroactively.

use crate::domain::models::{Delivery, Spark, SparkMessage, message_at};
use crate::app::state::AppState;
use crate::domain::time_util::{is_same_local_day, slots_in_window};
use crate::common::util::now_ms;
use crate::domain::models::WorkspaceData;
use std::time::Duration;
use tracing::{debug, info, warn};
use uuid::Uuid;

/// How often each real account's friends are refreshed from Douyin: the 火花
/// streak and avatar come from the chat list, which is too heavy to poll.
const CHAT_SYNC_INTERVAL_MS: i64 = 10 * 60_000;
const CHAT_SYNC_LIMIT: usize = 300;

pub async fn run_loop(state: AppState) {
    let interval = Duration::from_secs(state.cfg.scheduler_interval_secs.max(1));
    let mut last_tick = now_ms();
    info!(
        interval_secs = state.cfg.scheduler_interval_secs,
        "scheduler started"
    );
    loop {
        tokio::time::sleep(interval).await;
        let now = now_ms();
        let since = last_tick;
        last_tick = now;
        tick(&state, since, now).await;
    }
}

struct Due {
    schedule_id: String,
    spark_id: String,
    message: SparkMessage,
    slot: i64,
    spark: Spark,
}

/// Processes every schedule occurrence that falls in `(since, now]`.
pub async fn tick(state: &AppState, since: i64, now: i64) {
    let users = match state.db.connected_workspaces().await {
        Ok(users) => users,
        Err(err) => {
            warn!(error = %err, "scheduler failed to load workspaces");
            return;
        }
    };

    for (user_id, _) in users {
        sync_friends_if_due(state, &user_id, now).await;
        let user_lock = state.send_lock(&user_id);
        let _guard = user_lock.lock().await;
        let Some(ws) = state.db.load_workspace(&user_id).await.ok().flatten() else {
            continue;
        };
        if ws.douyin.is_none() {
            continue;
        }
        let due = collect_due(&ws, since, now);

        for item in due {
            let send_result = state
                .douyin
                .send_message(&user_id, &item.spark, &item.message)
                .await;
            if let Err(err) = &send_result {
                warn!(
                    user_id = %short_id(&user_id),
                    schedule_id = %item.schedule_id,
                    error = %err,
                    "scheduled send failed"
                );
            }
            let schedule_id = item.schedule_id.clone();
            let spark_id = item.spark_id.clone();
            let message = item.message.clone();
            let slot = item.slot;
            let committed = state.db.mutate_workspace(&user_id, |latest| {
                // Never record a second delivery for the same plan and day.
                if latest.history.iter().any(|d| {
                    d.schedule_id == schedule_id && is_same_local_day(d.scheduled_for, slot)
                }) {
                    return Ok(false);
                }
                let (status, error) = match &send_result {
                    Ok(()) => ("sent", None),
                    Err(err) => ("failed", Some(err.clone())),
                };
                latest.history.push(Delivery {
                    id: format!("delivery-{}", Uuid::new_v4().simple()),
                    schedule_id: schedule_id.clone(),
                    spark_id,
                    message,
                    status: status.to_string(),
                    scheduled_for: slot,
                    sent_at: now_ms(),
                    error,
                });
                latest.history.sort_by_key(|d| std::cmp::Reverse(d.sent_at));
                if send_result.is_ok() {
                    if let Some(schedule) =
                        latest.schedules.iter_mut().find(|s| s.id == schedule_id)
                    {
                        let len = schedule.messages.len().max(1);
                        schedule.next_index = (schedule.next_index + 1) % len;
                    }
                }
                Ok(true)
            })
            .await;
            match committed {
                Ok(true) => info!(
                    user_id = %short_id(&user_id),
                    schedule_id = %item.schedule_id,
                    slot = slot,
                    "scheduled delivery recorded"
                ),
                Ok(false) => debug!(
                    schedule_id = %item.schedule_id,
                    "scheduled delivery skipped (already recorded for that day)"
                ),
                Err(err) => warn!(error = %err, "failed to record scheduled delivery"),
            }
        }
    }
}

/// Refreshes every bound friend's 火花 streak and avatar from the Douyin chat
/// list, at most once per `CHAT_SYNC_INTERVAL_MS` per real account. A failed
/// refresh is logged and retried on the next interval; stored values stay put.
async fn sync_friends_if_due(state: &AppState, user_id: &str, now: i64) {
    let Some(ws) = state.db.load_workspace(user_id).await.ok().flatten() else {
        return;
    };
    if ws.douyin.is_none() {
        return;
    }
    if !ws.sparks.iter().any(|s| s.conversation_id.is_some()) {
        return;
    }
    if !state.claim_chat_sync(user_id, now, CHAT_SYNC_INTERVAL_MS) {
        return;
    }
    let chats = match state.douyin.list_chats(user_id, CHAT_SYNC_LIMIT).await {
        Ok(chats) => chats,
        Err(err) => {
            warn!(user_id = %short_id(user_id), error = ?err, "friend sync failed");
            return;
        }
    };
    let result = state
        .db
        .mutate_workspace(user_id, |latest| {
            let mut updated = 0usize;
            for spark in latest.sparks.iter_mut() {
                let Some(cid) = spark.conversation_id.as_deref() else {
                    continue;
                };
                let Some(chat) = chats.iter().find(|c| c.conversation_id == cid) else {
                    continue;
                };
                spark.streak = i64::from(chat.streak_days);
                spark.spark_status = Some(chat.spark_status);
                spark.spark_status_text = chat.spark_status_text.clone();
                spark.spark_status_until = chat.spark_status_until;
                if let Some(avatar) = &chat.avatar {
                    spark.avatar = Some(avatar.clone());
                }
                updated += 1;
            }
            Ok(updated)
        })
        .await;
    match result {
        Ok(updated) => debug!(
            user_id = %short_id(user_id),
            updated,
            "friend streaks synced"
        ),
        Err(err) => warn!(user_id = %short_id(user_id), error = ?err, "failed to store friend sync"),
    }
}

fn collect_due(ws: &WorkspaceData, since: i64, now: i64) -> Vec<Due> {
    let mut due = Vec::new();
    for schedule in &ws.schedules {
        if !schedule.enabled || schedule.messages.is_empty() {
            continue;
        }
        for slot in slots_in_window(schedule, since, now) {
            if slot <= schedule.enabled_at {
                continue;
            }
            let delivered_that_day = ws.history.iter().any(|item| {
                item.schedule_id == schedule.id && is_same_local_day(item.scheduled_for, slot)
            });
            if delivered_that_day {
                continue;
            }
            let Some(spark) = ws.sparks.iter().find(|s| s.id == schedule.spark_id) else {
                continue;
            };
            let Some(message) = message_at(schedule) else {
                continue;
            };
            due.push(Due {
                schedule_id: schedule.id.clone(),
                spark_id: spark.id.clone(),
                message,
                slot,
                spark: spark.clone(),
            });
        }
    }
    due
}

fn short_id(id: &str) -> String {
    id.chars().take(10).collect()
}
