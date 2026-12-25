use crate::domain::models::Schedule;
use chrono::{Datelike, Duration, Local, LocalResult, NaiveDate, NaiveDateTime, TimeZone};

/// Converts a local wall-clock time to Unix milliseconds, resolving DST
/// ambiguity to the earlier instant. Nonexistent local times (spring-forward
/// gaps) shift forward to the first valid wall time after the gap.
pub fn local_to_ms(naive: NaiveDateTime) -> i64 {
    match Local.from_local_datetime(&naive) {
        LocalResult::Single(dt) => dt.timestamp_millis(),
        LocalResult::Ambiguous(a, b) => a.timestamp_millis().min(b.timestamp_millis()),
        LocalResult::None => {
            let shifted = naive + Duration::hours(1);
            match Local.from_local_datetime(&shifted) {
                LocalResult::Single(dt) => dt.timestamp_millis(),
                LocalResult::Ambiguous(a, b) => a.timestamp_millis().min(b.timestamp_millis()),
                LocalResult::None => naive.and_utc().timestamp_millis(),
            }
        }
    }
}

pub fn local_date(ms: i64) -> NaiveDate {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(Local::now)
        .date_naive()
}

pub fn date_key_local(ms: i64) -> String {
    let d = local_date(ms);
    format!("{:04}-{:02}-{:02}", d.year(), d.month(), d.day())
}

pub fn is_same_local_day(a: i64, b: i64) -> bool {
    local_date(a) == local_date(b)
}

pub fn parse_time(time: &str) -> Option<(u32, u32)> {
    let (h, m) = time.split_once(':')?;
    if h.len() != 2 || m.len() != 2 {
        return None;
    }
    let h: u32 = h.parse().ok()?;
    let m: u32 = m.parse().ok()?;
    if h > 23 || m > 59 {
        return None;
    }
    Some((h, m))
}

/// Validates a schedule time as `HH:mm` in 24-hour form.
pub fn is_valid_time(time: &str) -> bool {
    parse_time(time).is_some() && time.len() == 5
}

/// The schedule's occurrence on a specific local date.
pub fn slot_for_date(date: NaiveDate, time: &str) -> Option<i64> {
    let (h, m) = parse_time(time)?;
    Some(local_to_ms(date.and_hms_opt(h, m, 0)?))
}

/// Today's occurrence of a schedule in local time, if today is a selected
/// weekday. Does not check `enabled`.
pub fn today_slot_ms(schedule: &Schedule, now_ms: i64) -> Option<i64> {
    let now = Local.timestamp_millis_opt(now_ms).single()?;
    let weekday = now.weekday().num_days_from_sunday() as u8;
    if !schedule.days.contains(&weekday) {
        return None;
    }
    slot_for_date(now.date_naive(), &schedule.time)
}

/// Every occurrence of `schedule` in `(since_ms, now_ms]`. Checks the local
/// dates of both endpoints so a window straddling midnight still evaluates
/// the previous day's slot.
pub fn slots_in_window(schedule: &Schedule, since_ms: i64, now_ms: i64) -> Vec<i64> {
    let mut out = Vec::new();
    let since_date = local_date(since_ms);
    let now_date = local_date(now_ms);
    let mut dates = vec![since_date];
    if now_date != since_date {
        dates.push(now_date);
    }
    for date in dates {
        let weekday = date.weekday().num_days_from_sunday() as u8;
        if !schedule.days.contains(&weekday) {
            continue;
        }
        let Some(slot) = slot_for_date(date, &schedule.time) else {
            continue;
        };
        if slot > since_ms && slot <= now_ms {
            out.push(slot);
        }
    }
    out.sort_unstable();
    out
}

pub fn now_local_naive(now_ms: i64) -> NaiveDateTime {
    Local
        .timestamp_millis_opt(now_ms)
        .single()
        .map(|d| d.naive_local())
        .unwrap_or_else(|| Local::now().naive_local())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::models::SparkMessage;

    #[test]
    fn time_validation() {
        assert!(is_valid_time("00:00"));
        assert!(is_valid_time("23:59"));
        assert!(!is_valid_time("24:00"));
        assert!(!is_valid_time("8:20"));
        assert!(!is_valid_time("12:60"));
        assert!(!is_valid_time("ab:cd"));
    }

    #[test]
    fn today_slot_respects_weekday_mask() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 23, 10, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis();
        let weekday = Local
            .timestamp_millis_opt(now)
            .single()
            .unwrap()
            .weekday()
            .num_days_from_sunday() as u8;
        let mut schedule = Schedule {
            id: "s".into(),
            spark_id: "p".into(),
            time: "12:30".into(),
            days: vec![weekday],
            messages: vec![SparkMessage::text("hi")],
            enabled: true,
            next_index: 0,
            created_at: 0,
            enabled_at: 0,
        };
        let slot = today_slot_ms(&schedule, now).expect("slot");
        assert!(slot > now);
        schedule.days = vec![(weekday + 1) % 7];
        assert!(today_slot_ms(&schedule, now).is_none());
    }

    #[test]
    fn window_straddling_midnight_includes_previous_day_slot() {
        let since = Local
            .with_ymd_and_hms(2026, 12, 23, 23, 58, 50)
            .single()
            .unwrap()
            .timestamp_millis();
        let now = Local
            .with_ymd_and_hms(2026, 12, 24, 0, 0, 5)
            .single()
            .unwrap()
            .timestamp_millis();
        let since_weekday = Local
            .timestamp_millis_opt(since)
            .single()
            .unwrap()
            .weekday()
            .num_days_from_sunday() as u8;
        let schedule = Schedule {
            id: "s".into(),
            spark_id: "p".into(),
            time: "23:59".into(),
            days: vec![since_weekday],
            messages: vec![SparkMessage::text("hi")],
            enabled: true,
            next_index: 0,
            created_at: 0,
            enabled_at: 0,
        };
        let slots = slots_in_window(&schedule, since, now);
        assert_eq!(slots.len(), 1);
        assert_eq!(
            slots[0],
            Local
                .with_ymd_and_hms(2026, 12, 23, 23, 59, 0)
                .single()
                .unwrap()
                .timestamp_millis()
        );
        // A window that starts after the slot must not include it.
        assert!(slots_in_window(&schedule, slots[0], now).is_empty());
    }
}
