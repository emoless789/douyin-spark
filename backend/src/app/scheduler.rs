//! Background automation loop: sends scheduled messages whose slot just passed.
//! Slots missed while the server was down or while disconnected are never sent
//! retroactively.

use crate::domain::models::{Delivery, Spark, SparkMessage, schedule_message};
use crate::app::settings;
use crate::app::state::AppState;
use crate::domain::time_util::{is_same_local_day, slots_in_window};
use crate::common::util::now_ms;
use crate::domain::models::UserState;
use std::time::Duration;
use tracing::{debug, info, warn};
use uuid::Uuid;

pub async fn run_loop(state: AppState) {
    let mut last_tick = now_ms();
    info!("scheduler started");
    loop {
        // Settings are re-read every cycle so admin changes (interval, on/off)
        // apply without a restart.
        let current = settings::load_or_default(&state).await;
        let interval = Duration::from_secs(current.scheduler_interval_secs.max(1));
        tokio::time::sleep(interval).await;
        let now = now_ms();
        if !current.scheduler_enabled {
            // Paused: advance the window so re-enabling never sends the
            // slots that were missed while paused.
            last_tick = now;
            continue;
        }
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
    let current = settings::load_or_default(state).await;
    let chat_sync_interval_ms = i64::try_from(current.chat_sync_interval_secs)
        .unwrap_or(i64::MAX)
        .saturating_mul(1000)
        .max(1);
    let chat_sync_limit = current.chat_sync_limit as usize;

    let users = match state.db.connected_states().await {
        Ok(users) => users,
        Err(err) => {
            warn!(error = %err, "scheduler failed to load states");
            return;
        }
    };

    for (user_id, _) in users {
        sync_friends_if_due(state, &user_id, now, chat_sync_interval_ms, chat_sync_limit).await;
        let user_lock = state.send_lock(&user_id);
        let _guard = user_lock.lock().await;
        let Some(ws) = state.db.load_state(&user_id).await.ok().flatten() else {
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
            let committed = state.db.mutate_state(&user_id, |latest| {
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
/// list, at most once per `interval_ms` per real account. A failed refresh is
/// logged and retried on the next interval; stored values stay put.
async fn sync_friends_if_due(
    state: &AppState,
    user_id: &str,
    now: i64,
    interval_ms: i64,
    limit: usize,
) {
    let Some(ws) = state.db.load_state(user_id).await.ok().flatten() else {
        return;
    };
    if ws.douyin.is_none() {
        return;
    }
    if !ws.sparks.iter().any(|s| s.conversation_id.is_some()) {
        return;
    }
    if !state.claim_chat_sync(user_id, now, interval_ms) {
        return;
    }
    let chats = match state.douyin.list_chats(user_id, limit).await {
        Ok(chats) => chats,
        Err(err) => {
            warn!(user_id = %short_id(user_id), error = ?err, "friend sync failed");
            return;
        }
    };
    let result = state
        .db
        .mutate_state(user_id, |latest| {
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

fn collect_due(ws: &UserState, since: i64, now: i64) -> Vec<Due> {
    let mut due = Vec::new();
    for schedule in &ws.schedules {
        if !schedule.enabled {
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
            let Some(message) = schedule_message(schedule) else {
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
