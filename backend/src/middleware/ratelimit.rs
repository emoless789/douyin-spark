use std::collections::HashMap;
use std::sync::Mutex;

/// Small in-memory fixed-window rate limiter for auth endpoints.
pub struct RateLimiter {
    buckets: Mutex<HashMap<String, (i64, u32)>>,
}

impl RateLimiter {
    pub fn new() -> Self {
        Self {
            buckets: Mutex::new(HashMap::new()),
        }
    }

    /// Counts one hit for `key`. Returns `Err(retry_after_secs)` when the
    /// limit for the current window is already exhausted.
    pub fn check(&self, key: &str, limit: u32, window_ms: i64, now_ms: i64) -> Result<(), u64> {
        let mut map = self.buckets.lock().unwrap_or_else(|p| p.into_inner());
        if map.len() > 4096 {
            map.retain(|_, (start, _)| now_ms - *start < 3_600_000);
        }
        let entry = map.entry(key.to_string()).or_insert((now_ms, 0));
        if now_ms - entry.0 >= window_ms {
            *entry = (now_ms, 0);
        }
        if entry.1 >= limit {
            let retry_ms = (entry.0 + window_ms - now_ms).max(1_000);
            return Err(((retry_ms + 999) / 1000) as u64);
        }
        entry.1 += 1;
        Ok(())
    }
}

impl Default for RateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_window_counts_and_resets() {
        let limiter = RateLimiter::new();
        assert!(limiter.check("k", 2, 1_000, 0).is_ok());
        assert!(limiter.check("k", 2, 1_000, 100).is_ok());
        let err = limiter.check("k", 2, 1_000, 200).unwrap_err();
        assert_eq!(err, 1);
        assert!(limiter.check("k", 2, 1_000, 1_000).is_ok());
        assert!(limiter.check("other", 2, 1_000, 200).is_ok());
    }
}
