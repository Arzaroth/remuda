//! The proxy's latest attempts, kept in memory for the page to pick up.
use std::collections::VecDeque;
use std::sync::Mutex;

use inferfolio::usage::requests::{Outcome, Request};
use remuda_proxy::Attempt;
use serde::Serialize;

use crate::fsx::now_ms;

pub const KEPT: usize = 512;
/// A client names its model freely, and a request body can be large.
const LONGEST: usize = 200;

/// One attempt as the page reads it. A new field is one more thing a page
/// learns about a client: add none without a decision.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Try {
    pub n: u64,
    pub call: u64,
    /// The key's id here, and its name once `serve` answers the page.
    pub key: Option<String>,
    pub provider: String,
    pub model: String,
    pub account: Option<String>,
    pub login: Option<String>,
    pub outcome: &'static str,
    #[serde(rename = "movedOn")]
    pub moved_on: bool,
    /// When it ended, which is before it is noted if the proxy had to look for
    /// another target.
    pub at: i64,
    pub ms: u64,
}

pub struct Feed {
    since: i64,
    kept: Mutex<(u64, VecDeque<Try>)>,
}

impl Default for Feed {
    fn default() -> Self {
        Feed {
            since: now_ms(),
            kept: Mutex::default(),
        }
    }
}

fn clipped(s: &str) -> String {
    s.chars().take(LONGEST).collect()
}

fn outcome(request: &Request) -> &'static str {
    match request.outcome {
        Outcome::Ok => "ok",
        Outcome::Canceled => "canceled",
        Outcome::Failed if matches!(request.status, 400..500 | 503 | 529) => "refused",
        Outcome::Failed => "failed",
    }
}

impl Feed {
    /// When this run began to listen.
    pub fn since(&self) -> i64 {
        self.since
    }

    pub fn note(&self, attempt: Attempt, request: &Request) {
        let mut seen = Try {
            n: 0,
            call: attempt.call,
            key: request.key.clone(),
            provider: request.provider.clone(),
            model: clipped(&request.model),
            account: request.account_id.clone(),
            login: request.name.clone(),
            outcome: outcome(request),
            moved_on: attempt.moved_on,
            at: request.at.saturating_add_unsigned(request.latency_ms),
            ms: u64::try_from(attempt.took.as_millis()).unwrap_or(u64::MAX),
        };
        if let Ok(mut kept) = self.kept.lock() {
            let (last, tries) = &mut *kept;
            *last += 1;
            seen.n = *last;
            if tries.len() == KEPT {
                tries.pop_front();
            }
            tries.push_back(seen);
        }
    }

    /// How many attempts were noted in this run.
    pub fn count(&self) -> u64 {
        self.kept.lock().map(|kept| kept.0).unwrap_or_default()
    }

    pub fn after(&self, n: u64) -> Vec<Try> {
        self.kept
            .lock()
            .map(|kept| kept.1.iter().filter(|t| t.n > n).cloned().collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::time::Duration;

    fn request(extra: Value) -> Request {
        let mut line = json!({
            "at": 1, "provider": "claude", "model": "claude-x", "format": "messages",
            "stream": false, "outcome": "ok", "status": 200, "latencyMs": 5000,
        });
        for (k, v) in extra.as_object().unwrap() {
            line[k] = v.clone();
        }
        serde_json::from_value(line).unwrap()
    }

    fn attempt(call: u64) -> Attempt {
        Attempt {
            call,
            moved_on: false,
            took: Duration::from_millis(40),
        }
    }

    #[test]
    fn only_the_latest_attempts_are_kept_and_each_is_handed_over_once() {
        let feed = Feed::default();
        assert!(feed.after(0).is_empty());
        assert_eq!(feed.count(), 0);
        for call in 0..KEPT as u64 + 5 {
            feed.note(attempt(call), &request(json!({})));
        }
        assert_eq!(feed.count(), KEPT as u64 + 5);
        let all = feed.after(0);
        assert_eq!(all.len(), KEPT);
        assert_eq!((all[0].n, all[KEPT - 1].n), (6, KEPT as u64 + 5));
        let new: Vec<u64> = feed.after(KEPT as u64 + 3).iter().map(|t| t.n).collect();
        assert_eq!(new, [KEPT as u64 + 4, KEPT as u64 + 5]);
        assert!(feed.after(KEPT as u64 + 5).is_empty());
    }

    #[test]
    fn a_long_model_name_is_clipped() {
        let feed = Feed::default();
        feed.note(attempt(1), &request(json!({"model": "é".repeat(1 << 20)})));
        assert_eq!(feed.after(0)[0].model, "é".repeat(LONGEST));
    }

    #[test]
    fn an_attempt_is_told_in_its_own_time_and_a_word_for_how_it_went() {
        let feed = Feed::default();
        for (outcome, status) in [
            ("ok", 200),
            ("failed", 429),
            ("failed", 503),
            ("failed", 529),
            ("failed", 502),
            ("failed", 200),
            ("canceled", 200),
        ] {
            feed.note(
                attempt(1),
                &request(json!({"outcome": outcome, "status": status})),
            );
        }
        let tries = feed.after(0);
        let words: Vec<&str> = tries.iter().map(|t| t.outcome).collect();
        assert_eq!(
            words,
            [
                "ok", "refused", "refused", "refused", "failed", "failed", "canceled"
            ]
        );
        assert!(tries.iter().all(|t| t.ms == 40));
    }

    #[test]
    fn an_attempt_noted_late_still_ended_when_it_did() {
        let feed = Feed::default();
        feed.note(
            attempt(1),
            &request(json!({"at": 1_700_000_000_000_i64, "latencyMs": 5000})),
        );
        assert_eq!(feed.after(0)[0].at, 1_700_000_005_000);
    }
}
