//! The Usage tab's Value view: what a week of each plan bought, in API
//! dollars per percent of its weekly window.
//!
//! The weeks are TokenGauge's window history (`closed`, and the trails of the
//! weeks still open), the dollars its usage export by the hour, both by login.
//! A week's spend is every row of its login in the stretch the week covers, a
//! row it covers only in part counted in proportion: an hour, a UTC day the
//! record kept only by the day, or a local day from a TokenGauge that exports
//! no hours. Spend no record attributes (before
//! remuda's ledger, from a machine without remuda) is shown beside it rather
//! than guessed at, since it may be this login's.
//!
//! A login's week is its first weekly window of the three fixed ones at the
//! time: an extra or later weekly window counts one model's use, and a week's
//! spend is every model's. A login whose weekly window moved to another slot
//! keeps the weeks that ended before the move; a week the move cut through
//! is not counted, since its percent covers the whole of it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use inferfolio::snapshot::samples;
use inferfolio::usage::export::{Row, UsageExport};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::Serialize;
use serde_json::Value;

const HOUR_MS: i64 = 3_600_000;
const WEEK_MINUTES: u64 = 10_080;
const FIXED: [&str; 3] = ["primary", "secondary", "tertiary"];

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Week {
    pub provider: String,
    pub login: Option<String>,
    /// The account digest the week's spend was matched by.
    pub account: Option<String>,
    pub opened_at: i64,
    /// When it reset, or now for a week still open.
    pub ends_at: i64,
    pub open: bool,
    /// Percent of the week's allowance used, at the last reading.
    pub used: u64,
    /// API dollars this login spent in the week.
    pub usd: f64,
    /// `usd / used`; `None` below 1%.
    pub usd_per_percent: Option<f64>,
    /// The provider's spend in the week that no record attributes to a login.
    pub unattributed_usd: f64,
    /// The usage record starts after the week opened.
    pub partial: bool,
    /// Some of the login's usage in the week had no price, so `usd` is short.
    pub unpriced: bool,
    /// Some usage no record attributes to a login had no price, so
    /// `unattributed_usd` is short.
    pub unattributed_unpriced: bool,
    /// Changes in Claude's shared allowance matched to hourly model spend.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub intervals: Vec<Interval>,
}

/// One weekly window instance as the history file has it.
struct Span<'a> {
    record: &'a Value,
    provider: String,
    login: Option<String>,
    digest: Option<String>,
    window: String,
    opened: i64,
    resets: i64,
    used: u64,
    open: bool,
}

fn ms(v: Option<&Value>) -> Option<i64> {
    Some(v?.as_str()?.parse::<Timestamp>().ok()?.as_millisecond())
}

fn spans(history: &Value, now: i64) -> Vec<Span<'_>> {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let weekly = |v: &Value| {
        v.get("windowMinutes").and_then(Value::as_u64) == Some(WEEK_MINUTES)
            && v.get("window")
                .and_then(Value::as_str)
                .is_some_and(|w| FIXED.contains(&w))
    };
    let list = |k: &str| {
        history
            .get(k)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|v| weekly(v))
    };
    let mut out = Vec::new();
    for c in list("closed") {
        let (Some(provider), Some(window), Some(opened), Some(resets), Some(used)) = (
            text(c, "provider"),
            text(c, "window"),
            ms(c.get("openedAt")),
            ms(c.get("resetsAt")),
            c.get("used").and_then(Value::as_u64),
        ) else {
            continue;
        };
        out.push(Span {
            record: c,
            provider,
            login: text(c, "credential"),
            digest: text(c, "accountDigest"),
            window,
            opened,
            resets,
            used,
            open: false,
        });
    }
    for t in list("trails") {
        let (Some(provider), Some(window), Some(resets)) = (
            text(t, "provider"),
            text(t, "window"),
            ms(t.get("resetsAt")),
        ) else {
            continue;
        };
        let used = t
            .get("samples")
            .and_then(Value::as_array)
            .and_then(|s| s.last()?.get(1)?.as_u64());
        if resets <= now {
            continue;
        }
        let due = resets - WEEK_MINUTES as i64 * 60_000;
        out.push(Span {
            record: t,
            provider,
            login: text(t, "credential"),
            digest: text(t, "accountDigest"),
            window,
            opened: ms(t.get("openedAt")).map_or(due, |at| at.max(due)),
            resets,
            used: used.unwrap_or(0),
            open: true,
        });
    }
    out
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Interval {
    from: i64,
    until: i64,
    used: u64,
    usd: BTreeMap<String, f64>,
    #[serde(skip)]
    incomplete: bool,
}

/// TokenGauge saves the first and last sighting of each integer percent.
/// Only cut at an hour where we know the reading: exactly on a sample, or
/// between equal ones. A change straddling the hour joins the hours on
/// either side. Keep flat intervals too, or rounding biases the rate up.
fn intervals(s: &Span, start: i64, end: i64) -> Vec<Interval> {
    let Some(digest) = s.digest.as_deref() else {
        return vec![];
    };
    if s.provider != "claude"
        || s.record.get("accountDigest").and_then(Value::as_str) != Some(digest)
    {
        return vec![];
    }
    let Some(samples) = samples(s.record) else {
        return vec![];
    };
    let mut previous = None;
    let mut out = Vec::new();
    let mut boundary = None;
    for (at, used) in samples {
        if at > end || used == 100 {
            break;
        }
        if at < start {
            continue;
        }
        let mut first = at;
        if let Some((last, before)) = previous {
            if at <= last || used < before {
                break;
            }
            if used == before {
                first = last + 1;
            }
        }
        previous = Some((at, used));
        let mut hour = first + (-first).rem_euclid(HOUR_MS);
        while hour <= at && out.len() < (WEEK_MINUTES / 60) as usize {
            if let Some((from, before)) = boundary {
                out.push(Interval {
                    from,
                    until: hour,
                    used: used - before,
                    usd: BTreeMap::new(),
                    incomplete: false,
                });
            }
            boundary = Some((hour, used));
            hour += HOUR_MS;
        }
    }
    out
}

/// An unclaimed or unpriced row could explain any part of the change.
/// Discard the whole interval it touches, likewise for daily totals.
fn match_spend(intervals: &mut [Interval], row: &Row, start: i64, end: i64) {
    let cost = row.usd.map(|c| c.total()).unwrap_or_default();
    if cost == 0.0 && row.tokens.total() == 0 {
        return;
    }
    let first = intervals.partition_point(|i| i.until <= start);
    for i in intervals[first..].iter_mut().take_while(|i| i.from < end) {
        if row.login.is_none()
            || end.checked_sub(start) != Some(HOUR_MS)
            || start < i.from
            || end > i.until
            || cost <= 0.0
            || row.model.is_empty()
        {
            i.incomplete = true;
        } else {
            *i.usd.entry(row.model.clone()).or_default() += cost;
        }
    }
}

/// The weeks of every login, newest first. A week's login is the account
/// digest TokenGauge recorded with it when `known` holds it, else the one
/// `digests` gives its provider and name: a name the store reused for another
/// account names the stored one.
pub fn weeks(
    history: &Value,
    export: &UsageExport,
    digests: &HashMap<(String, String), String>,
    known: &HashSet<String>,
    tz: &TimeZone,
    now: i64,
) -> Vec<Week> {
    let mut spans = spans(history, now);
    for s in &mut spans {
        let named = s
            .login
            .as_ref()
            .and_then(|name| digests.get(&(s.provider.clone(), name.clone())))
            .cloned();
        s.digest = s.digest.take().filter(|d| known.contains(d)).or(named);
    }
    let slot = |w: &str| FIXED.iter().position(|f| *f == w).unwrap_or(FIXED.len());
    let shadowed: Vec<bool> = spans
        .iter()
        .map(|s| {
            spans.iter().any(|t| {
                (&t.provider, &t.login, &t.digest) == (&s.provider, &s.login, &s.digest)
                    && slot(&t.window) < slot(&s.window)
                    && t.opened < s.resets
                    && s.opened < t.resets
            })
        })
        .collect();
    let mut shadowed = shadowed.into_iter();
    spans.retain(|_| !shadowed.next().unwrap_or(false));
    spans.sort_by(|a, b| {
        (&a.provider, &a.login, &a.digest, &a.window, a.opened).cmp(&(
            &b.provider,
            &b.login,
            &b.digest,
            &b.window,
            b.opened,
        ))
    });
    let day_ms = |date: &str| -> Option<(i64, i64)> {
        let day = date.parse::<Date>().ok()?;
        let start = day.to_zoned(tz.clone()).ok()?;
        let end = day.tomorrow().ok()?.to_zoned(tz.clone()).ok()?;
        Some((
            start.timestamp().as_millisecond(),
            end.timestamp().as_millisecond(),
        ))
    };
    let stretches: Vec<Option<(i64, i64)>> = export
        .rows
        .iter()
        .map(|r| match (r.from, r.until) {
            (Some(from), Some(until)) if from < until => Some((from, until)),
            _ => day_ms(&r.date),
        })
        .collect();
    let covers_from = export
        .covers_from
        .as_deref()
        .and_then(day_ms)
        .map(|(s, _)| s);
    let seen = export.generated_at.min(now);
    let mut out = Vec::new();
    for (i, s) in spans.iter().enumerate() {
        let next = spans
            .get(i + 1)
            .filter(|n| {
                (&n.provider, &n.login, &n.digest, &n.window)
                    == (&s.provider, &s.login, &s.digest, &s.window)
            })
            .map(|n| n.opened);
        let ends = if s.open {
            now
        } else {
            next.map_or(s.resets, |n| n.min(s.resets))
        };
        let digest = s.digest.as_ref();
        let (mut usd, mut unattributed, mut unpriced, mut nobody_unpriced) =
            (0.0, 0.0, false, false);
        let mut matched = intervals(
            s,
            s.opened.max(covers_from.unwrap_or(i64::MAX)),
            ends.min(seen),
        );
        for (row, stretch) in export.rows.iter().zip(&stretches) {
            let Some((start, end)) = *stretch else {
                continue;
            };
            if row.provider != s.provider {
                continue;
            }
            let overlap = (end.min(ends).min(seen) - start.max(s.opened)).max(0);
            if overlap == 0 {
                continue;
            }
            if !matched.is_empty() && (row.login.is_none() || row.login.as_ref() == digest) {
                match_spend(&mut matched, row, start, end);
            }
            let Some(cost) = row.usd else {
                nobody_unpriced |= row.tokens.total() > 0 && row.login.is_none();
                unpriced |=
                    row.tokens.total() > 0 && row.login.as_ref() == digest && digest.is_some();
                continue;
            };
            // The row running when the export was made holds what was spent
            // by then, not all of it.
            let length = end.min(seen).saturating_sub(start);
            let share = cost.total() * overlap as f64 / length.max(overlap) as f64;
            match (&row.login, digest) {
                (None, _) => unattributed += share,
                (Some(l), Some(d)) if l == d => usd += share,
                _ => {}
            }
        }
        matched.retain(|i| !i.incomplete && !i.usd.is_empty());
        out.push(Week {
            intervals: matched,
            provider: s.provider.clone(),
            login: s.login.clone(),
            account: s.digest.clone(),
            opened_at: s.opened,
            ends_at: ends,
            open: s.open,
            used: s.used,
            usd,
            usd_per_percent: (s.used > 0 && digest.is_some()).then(|| usd / s.used as f64),
            unattributed_usd: unattributed,
            partial: covers_from.is_none_or(|from| from > s.opened),
            unpriced,
            unattributed_unpriced: nobody_unpriced,
        });
    }
    out.sort_by_key(|w| std::cmp::Reverse(w.opened_at));
    out
}

/// TokenGauge's window histories beside its snapshot, in the order to read
/// them: the fleet's view while fleet sync keeps one, then this machine's own.
pub fn history_paths(snapshot: &Path) -> [std::path::PathBuf; 2] {
    [
        snapshot.with_file_name("tokengauge-window-fleet.json"),
        snapshot.with_file_name("tokengauge-window-history.json"),
    ]
}

/// TokenGauge's window history, beside its snapshot: `Null` when there is
/// none yet, an error when it is there and cannot be read.
pub fn history(snapshot: &Path) -> anyhow::Result<Value> {
    for path in history_paths(snapshot) {
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                return serde_json::from_str(&text)
                    .map_err(|e| anyhow::anyhow!("{} does not parse: {e}", path.display()));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(anyhow::anyhow!("{} could not be read: {e}", path.display())),
        }
    }
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const DAY: i64 = 86_400_000;
    const HOUR: i64 = 3_600_000;
    // 2026-10-05T00:00:00Z, a Monday.
    const MON: i64 = 1_791_158_400_000;

    fn iso(ms: i64) -> String {
        Timestamp::from_millisecond(ms).unwrap().to_string()
    }

    fn closed(login: &str, window: &str, minutes: u64, opened: i64, used: u64) -> Value {
        json!({"provider": "codex", "credential": login, "window": window, "windowMinutes": minutes,
               "openedAt": iso(opened), "resetsAt": iso(opened + minutes as i64 * 60_000),
               "used": used, "seenAt": iso(opened + DAY)})
    }

    fn export(rows: &[(&str, Option<&str>, f64)], covers_from: Option<&str>) -> UsageExport {
        serde_json::from_value(json!({
            "schemaVersion": 1, "generatedAt": i64::MAX, "currency": "USD", "coversFrom": covers_from,
            "rows": rows.iter().map(|(date, login, usd)| json!({
                "date": date, "provider": "codex", "model": "gpt-6", "login": login, "source": "cli",
                "tokens": {"input": 0, "output": 0, "cacheWrite5m": 0, "cacheWrite1h": 0, "cacheRead": 0},
                "usd": {"input": usd, "output": 0.0, "cacheWrite": 0.0, "cacheRead": 0.0}
            })).collect::<Vec<_>>()
        }))
        .unwrap()
    }

    fn hourly(rows: &[(i64, Option<&str>, f64)]) -> UsageExport {
        let mut export = export(
            &rows
                .iter()
                .map(|(_, login, usd)| ("2026-10-08", *login, *usd))
                .collect::<Vec<_>>(),
            Some("2026-09-01"),
        );
        for (row, (from, ..)) in export.rows.iter_mut().zip(rows) {
            (row.from, row.until) = (Some(*from), Some(from + HOUR));
        }
        export
    }

    fn digests() -> HashMap<(String, String), String> {
        HashMap::from([
            (("codex".into(), "work".into()), "d-work".into()),
            (("codex".into(), "perso".into()), "d-perso".into()),
        ])
    }

    fn known() -> HashSet<String> {
        digests().into_values().collect()
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    fn claude_week(samples: Value, mut rows: UsageExport) -> Week {
        let mut week = closed("work", "secondary", WEEK_MINUTES, MON, 100);
        week["provider"] = json!("claude");
        week["accountDigest"] = json!("d-work");
        week["samples"] = samples;
        let mut scoped = week.clone();
        scoped["window"] = json!("claude-weekly-scoped-fable");
        for row in &mut rows.rows {
            row.provider = "claude".into();
        }
        let history = json!({"closed": [week, scoped]});
        let mut weeks = weeks(
            &history,
            &rows,
            &HashMap::new(),
            &known(),
            &TimeZone::UTC,
            MON + 8 * DAY,
        );
        assert_eq!(weeks.len(), 1);
        weeks.pop().unwrap()
    }

    #[test]
    fn model_spend_uses_whole_hours_between_known_readings_before_the_cap() {
        let mut rows = hourly(&[
            (MON, Some("d-work"), 1.0),
            (MON + HOUR, Some("d-work"), 2.0),
            (MON + HOUR, Some("d-work"), 3.0),
            (MON + 2 * HOUR, Some("d-work"), 4.0),
            (MON + 2 * HOUR, Some("d-perso"), 50.0),
            (MON + 3 * HOUR, Some("d-work"), 6.0),
        ]);
        rows.rows[1].model = "opus".into();
        let w = claude_week(
            json!([
                [MON, 84],
                [MON + HOUR - 1, 86],
                [MON + HOUR + 1, 88],
                [MON + 2 * HOUR - 1, 95],
                [MON + 3 * HOUR + 1, 95],
                [MON + 4 * HOUR, 100],
                [MON + 5 * HOUR, 99]
            ]),
            rows,
        );
        assert_eq!(w.usd, 16.0);
        assert_eq!(
            serde_json::to_value(w.intervals).unwrap(),
            json!([
                {"from": MON, "until": MON + 2 * HOUR, "used": 11, "usd": {"gpt-6": 4.0, "opus": 2.0}},
                {"from": MON + 2 * HOUR, "until": MON + 3 * HOUR, "used": 0, "usd": {"gpt-6": 4.0}}
            ])
        );
    }

    #[test]
    fn model_spend_skips_ambiguous_intervals_and_stops_at_a_refill_or_the_export() {
        let samples = json!([
            [MON, 0],
            [MON + HOUR, 5],
            [MON + 2 * HOUR, 8],
            [MON + 3 * HOUR, 9],
            [MON + 4 * HOUR, 1],
            [MON + 5 * HOUR, 4]
        ]);
        let mut rows = hourly(&[
            (MON, Some("d-work"), 1.0),
            (MON, None, 2.0),
            (MON + HOUR, Some("d-work"), 3.0),
            (MON + HOUR, Some("d-work"), 4.0),
            (MON + 2 * HOUR, Some("d-work"), 5.0),
            (MON + 4 * HOUR, Some("d-work"), 6.0),
        ]);
        rows.rows[3].usd = None;
        rows.rows[3].tokens.output = 5;
        let w = claude_week(samples.clone(), rows.clone());
        assert_eq!(w.intervals.len(), 1);
        assert_eq!(w.intervals[0].from, MON + 2 * HOUR);
        rows.generated_at = MON + 3 * HOUR - 1;
        assert!(
            claude_week(samples.clone(), rows.clone())
                .intervals
                .is_empty()
        );
        rows.generated_at = i64::MAX;
        rows.rows[4].until = Some(MON + 2 * HOUR + DAY);
        assert!(claude_week(samples, rows).intervals.is_empty());
    }

    #[test]
    fn model_spend_needs_the_recorded_account_even_when_the_week_can_fall_back_to_a_name() {
        let mut rows = hourly(&[(MON, Some("d-work"), 10.0)]);
        rows.rows[0].provider = "claude".into();
        let mut history = json!({"trails": [{"provider": "claude", "credential": "work",
            "accountDigest": "forgotten", "window": "secondary", "windowMinutes": WEEK_MINUTES,
            "resetsAt": iso(MON + 7 * DAY), "samples": [[MON, 0], [MON + HOUR, 5]]}]});
        let named = HashMap::from([(("claude".into(), "work".into()), "d-work".into())]);
        let open = |h: &Value| weeks(h, &rows, &named, &known(), &TimeZone::UTC, MON + 2 * HOUR);
        assert_eq!(open(&history)[0].usd, 10.0);
        assert!(open(&history)[0].intervals.is_empty());
        history["trails"][0]["accountDigest"] = json!("d-work");
        assert_eq!(open(&history)[0].intervals[0].used, 5);
    }

    #[test]
    fn model_spend_leaves_out_an_hour_the_login_spent_nothing_in() {
        let w = claude_week(
            json!([[MON, 0], [MON + HOUR, 5], [MON + 2 * HOUR, 8]]),
            hourly(&[(MON + HOUR, Some("d-work"), 3.0)]),
        );
        assert_eq!(w.intervals.len(), 1);
        assert_eq!(w.intervals[0].from, MON + HOUR);
    }

    #[test]
    fn model_spend_is_matched_for_claude_only() {
        let mut week = closed("work", "secondary", WEEK_MINUTES, MON, 100);
        week["accountDigest"] = json!("d-work");
        week["samples"] = json!([[MON, 0], [MON + HOUR, 5]]);
        let weeks = weeks(
            &json!({"closed": [week]}),
            &hourly(&[(MON, Some("d-work"), 3.0)]),
            &HashMap::new(),
            &known(),
            &TimeZone::UTC,
            MON + 8 * DAY,
        );
        assert_eq!(weeks[0].usd, 3.0);
        assert!(weeks[0].intervals.is_empty());
    }

    #[test]
    fn model_spend_starts_where_the_usage_record_does() {
        let samples = json!([
            [MON + DAY - HOUR, 2],
            [MON + DAY + HOUR, 6],
            [MON + DAY + 2 * HOUR, 9]
        ]);
        let mut rows = hourly(&[
            (MON + DAY, Some("d-work"), 1.0),
            (MON + DAY + HOUR, Some("d-work"), 2.0),
        ]);
        rows.covers_from = Some("2026-10-06".into());
        let w = claude_week(samples.clone(), rows.clone());
        assert_eq!(w.intervals.len(), 1);
        assert_eq!(w.intervals[0].from, MON + DAY + HOUR);
        rows.covers_from = None;
        assert!(claude_week(samples, rows).intervals.is_empty());
    }

    #[test]
    fn model_spend_drops_an_interval_a_row_only_partly_inside_it_or_longer_than_an_hour_touches() {
        let long = json!([[MON, 0], [MON + 4 * DAY, 7]]);
        let mut rows = hourly(&[
            (MON + 3 * HOUR, Some("d-work"), 1.0),
            (MON + DAY, Some("d-work"), 2.0),
        ]);
        assert_eq!(claude_week(long.clone(), rows.clone()).intervals.len(), 1);
        rows.rows[1].until = Some(MON + 2 * DAY);
        assert!(claude_week(long.clone(), rows.clone()).intervals.is_empty());
        (rows.rows[1].from, rows.rows[1].until) = (None, None);
        assert!(claude_week(long, rows).intervals.is_empty());

        let hours = json!([[MON, 0], [MON + HOUR, 3], [MON + 2 * HOUR, 5]]);
        let mut rows = hourly(&[
            (MON, Some("d-work"), 1.0),
            (MON + HOUR, Some("d-work"), 1.0),
            (MON + HOUR / 2, Some("d-work"), 1.0),
        ]);
        assert!(
            claude_week(hours.clone(), rows.clone())
                .intervals
                .is_empty()
        );
        rows.rows.pop();
        rows.rows.push(rows.rows[0].clone());
        (rows.rows[2].from, rows.rows[2].until) = (Some(i64::MIN), Some(i64::MAX));
        assert!(claude_week(hours, rows).intervals.is_empty());
    }

    #[test]
    fn model_spend_ignores_an_empty_row_and_drops_the_interval_of_a_nameless_model() {
        let samples = json!([[MON, 0], [MON + HOUR, 3], [MON + 2 * HOUR, 5]]);
        let mut rows = hourly(&[
            (MON, Some("d-work"), 1.0),
            (MON, Some("d-work"), 0.0),
            (MON + HOUR, Some("d-work"), 2.0),
        ]);
        rows.rows[2].model = String::new();
        let w = claude_week(samples, rows);
        assert_eq!(w.intervals.len(), 1);
        assert_eq!(w.intervals[0].usd["gpt-6"], 1.0);
    }

    #[test]
    fn model_spend_stops_at_a_reading_out_of_order_and_takes_one_at_the_end_of_the_record() {
        let rows = hourly(&[
            (MON, Some("d-work"), 1.0),
            (MON + HOUR, Some("d-work"), 2.0),
        ]);
        let twice = json!([
            [MON, 0],
            [MON + HOUR, 5],
            [MON + HOUR, 7],
            [MON + 2 * HOUR, 9]
        ]);
        assert_eq!(claude_week(twice, rows.clone()).intervals.len(), 1);

        let mut ended = rows;
        ended.generated_at = MON + HOUR;
        let w = claude_week(
            json!([[MON, 0], [MON + HOUR, 5], [MON + 2 * HOUR, 9]]),
            ended,
        );
        assert_eq!(w.intervals.len(), 1);
        assert_eq!(w.intervals[0].used, 5);
    }

    #[test]
    fn model_spend_is_at_most_a_week_of_hours_whatever_the_record_claims() {
        let mut week = closed("work", "secondary", WEEK_MINUTES, MON, 3);
        week["provider"] = json!("claude");
        week["accountDigest"] = json!("d-work");
        week["resetsAt"] = json!(iso(MON + 9 * DAY));
        week["samples"] = json!([[MON, 3], [MON + 9 * DAY, 3]]);
        let spent: Vec<_> = (0..9 * 24)
            .map(|h| (MON + h * HOUR, Some("d-work"), 1.0))
            .collect();
        let mut rows = hourly(&spent);
        for row in &mut rows.rows {
            row.provider = "claude".into();
        }
        let weeks = weeks(
            &json!({"closed": [week]}),
            &rows,
            &HashMap::new(),
            &known(),
            &TimeZone::UTC,
            MON + 10 * DAY,
        );
        assert_eq!(weeks[0].intervals.len(), 168);
    }

    #[test]
    fn a_week_counts_its_logins_days_and_a_day_it_covers_in_part_in_proportion() {
        let opened = MON + DAY / 2;
        let history = json!({"closed": [closed("work", "primary", WEEK_MINUTES, opened, 40)]});
        let rows = export(
            &[
                ("2026-10-04", Some("d-work"), 99.0),
                ("2026-10-05", Some("d-work"), 10.0),
                ("2026-10-06", Some("d-work"), 30.0),
                ("2026-10-06", Some("d-perso"), 500.0),
                ("2026-10-07", None, 8.0),
                ("2026-10-12", Some("d-work"), 20.0),
                ("2026-10-13", Some("d-work"), 99.0),
            ],
            Some("2026-09-01"),
        );
        let weeks = weeks(
            &history,
            &rows,
            &digests(),
            &known(),
            &TimeZone::UTC,
            MON + 30 * DAY,
        );
        assert_eq!(weeks.len(), 1);
        let w = &weeks[0];
        assert!(close(w.usd, 5.0 + 30.0 + 10.0), "{}", w.usd);
        assert!(close(w.unattributed_usd, 8.0));
        assert!(close(w.usd_per_percent.unwrap(), 45.0 / 40.0));
        assert_eq!(
            (w.opened_at, w.ends_at, w.used),
            (opened, opened + 7 * DAY, 40)
        );
        assert!(!w.open && !w.partial);
    }

    #[test]
    fn a_week_reset_early_ends_where_the_next_opened_and_the_open_week_runs_to_now() {
        let next = MON + 3 * DAY;
        let now = next + DAY;
        let history = json!({
            "closed": [closed("work", "primary", WEEK_MINUTES, MON, 70)],
            "trails": [{"provider": "codex", "credential": "work", "window": "primary",
                        "windowMinutes": WEEK_MINUTES, "resetsAt": iso(next + 7 * DAY),
                        "samples": [[next, 0], [next + DAY / 2, 12]]}]
        });
        let rows = export(
            &[
                ("2026-10-05", Some("d-work"), 7.0),
                ("2026-10-08", Some("d-work"), 6.0),
                ("2026-10-09", Some("d-work"), 100.0),
            ],
            Some("2026-09-01"),
        );
        let weeks = weeks(&history, &rows, &digests(), &known(), &TimeZone::UTC, now);
        assert_eq!(weeks.len(), 2);
        let (open, shut) = (&weeks[0], &weeks[1]);
        assert!(open.open && open.used == 12 && open.ends_at == now);
        assert!(close(open.usd, 6.0));
        assert!(!shut.open && shut.ends_at == next);
        assert!(close(shut.usd, 7.0));
    }

    #[test]
    fn spend_by_the_hour_goes_to_the_week_it_was_spent_in_not_the_day_s_share() {
        let reset = MON + 3 * DAY + 17 * HOUR;
        let now = reset + DAY;
        let history = json!({
            "closed": [closed("work", "primary", WEEK_MINUTES, reset - 7 * DAY, 100)],
            "trails": [{"provider": "codex", "credential": "work", "window": "primary",
                        "windowMinutes": WEEK_MINUTES, "resetsAt": iso(reset + 7 * DAY),
                        "samples": [[reset, 0], [now, 0]]}]
        });
        let rows = hourly(&[
            (reset - 8 * HOUR, Some("d-work"), 300.0),
            (reset - HOUR, Some("d-work"), 100.0),
            (reset, Some("d-work"), 0.0),
            (now - HOUR / 2, Some("d-work"), 2.0),
        ]);
        let weeks = weeks(&history, &rows, &digests(), &known(), &TimeZone::UTC, now);
        let (open, shut) = (&weeks[0], &weeks[1]);
        assert!(open.open && open.opened_at == reset);
        assert!(close(open.usd, 2.0), "{}", open.usd);
        assert_eq!(shut.ends_at, reset);
        assert!(close(shut.usd, 400.0), "{}", shut.usd);
    }

    #[test]
    fn a_row_still_running_splits_as_it_stood_when_exported_however_long_ago() {
        let reset = MON + 3 * DAY + 17 * HOUR + 30_000;
        let history = json!({
            "closed": [closed("work", "primary", WEEK_MINUTES, reset - 7 * DAY, 100)],
            "trails": [{"provider": "codex", "credential": "work", "window": "primary",
                        "windowMinutes": WEEK_MINUTES, "resetsAt": iso(reset + 7 * DAY),
                        "samples": [[reset, 0]]}]
        });
        let mut rows = hourly(&[(reset - 30_000, Some("d-work"), 6.0)]);
        rows.generated_at = reset + 30_000;
        for now in [reset + 30_000, reset + 60_000] {
            let weeks = weeks(&history, &rows, &digests(), &known(), &TimeZone::UTC, now);
            let (open, shut) = (&weeks[0], &weeks[1]);
            assert!(close(open.usd, 3.0), "{now}: {}", open.usd);
            assert!(close(shut.usd, 3.0), "{now}: {}", shut.usd);
        }
    }

    #[test]
    fn a_reset_that_left_resets_at_in_place_opens_the_open_week_where_the_trail_says() {
        let reset = MON + 3 * DAY;
        let now = reset + DAY;
        let history = json!({
            "closed": [{"provider": "codex", "credential": "work", "window": "primary",
                        "windowMinutes": WEEK_MINUTES, "openedAt": iso(MON),
                        "resetsAt": iso(MON + 7 * DAY), "used": 90, "seenAt": iso(reset)}],
            "trails": [{"provider": "codex", "credential": "work", "window": "primary",
                        "windowMinutes": WEEK_MINUTES, "resetsAt": iso(MON + 7 * DAY),
                        "openedAt": iso(reset), "samples": [[reset + DAY / 4, 2], [now, 10]]}]
        });
        let rows = export(
            &[
                ("2026-10-05", Some("d-work"), 7.0),
                ("2026-10-08", Some("d-work"), 6.0),
            ],
            Some("2026-09-01"),
        );
        let weeks = weeks(&history, &rows, &digests(), &known(), &TimeZone::UTC, now);
        assert_eq!(weeks.len(), 2);
        let (open, shut) = (&weeks[0], &weeks[1]);
        assert!(open.open && open.opened_at == reset && open.used == 10);
        assert!(close(open.usd, 6.0), "{}", open.usd);
        assert_eq!((shut.opened_at, shut.ends_at, shut.used), (MON, reset, 90));
        assert!(close(shut.usd, 7.0), "{}", shut.usd);
    }

    #[test]
    fn a_login_s_week_is_its_first_weekly_fixed_window() {
        let history = json!({"closed": [
            closed("work", "primary", 300, MON, 90),
            closed("work", "secondary", WEEK_MINUTES, MON, 50),
            closed("work", "tertiary", WEEK_MINUTES, MON, 80),
            {"provider": "codex", "credential": "work", "window": "fable", "windowMinutes": WEEK_MINUTES,
             "openedAt": iso(MON), "resetsAt": iso(MON + 7 * DAY), "used": 5, "seenAt": iso(MON)}
        ]});
        let weeks = weeks(
            &history,
            &export(&[], None),
            &digests(),
            &known(),
            &TimeZone::UTC,
            MON + 30 * DAY,
        );
        assert_eq!(weeks.iter().map(|w| w.used).collect::<Vec<_>>(), [50]);
    }

    #[test]
    fn a_login_whose_weekly_window_moved_keeps_its_earlier_weeks() {
        let later = MON + 7 * DAY;
        let history = json!({"closed": [
            closed("work", "secondary", WEEK_MINUTES, MON, 50),
            closed("work", "primary", 300, MON, 90),
            closed("work", "primary", WEEK_MINUTES, later, 30),
            closed("work", "secondary", WEEK_MINUTES, later, 70)
        ]});
        let weeks = weeks(
            &history,
            &export(&[], None),
            &digests(),
            &known(),
            &TimeZone::UTC,
            MON + 30 * DAY,
        );
        assert_eq!(weeks.iter().map(|w| w.used).collect::<Vec<_>>(), [30, 50]);
    }

    #[test]
    fn a_week_counts_the_account_it_was_recorded_for_when_the_name_moved_on() {
        let mut old = closed("work", "primary", WEEK_MINUTES, MON, 40);
        old["accountDigest"] = json!("d-gone");
        let mut stranger = closed("perso", "primary", WEEK_MINUTES, MON, 40);
        stranger["accountDigest"] = json!("d-unknown");
        let history = json!({"closed": [old, stranger]});
        let rows = export(
            &[
                ("2026-10-06", Some("d-gone"), 8.0),
                ("2026-10-06", Some("d-work"), 100.0),
                ("2026-10-06", Some("d-perso"), 4.0),
            ],
            None,
        );
        let mut known = known();
        known.insert("d-gone".into());
        let weeks = weeks(
            &history,
            &rows,
            &digests(),
            &known,
            &TimeZone::UTC,
            MON + 30 * DAY,
        );
        let of = |login: &str| {
            weeks
                .iter()
                .find(|w| w.login.as_deref() == Some(login))
                .unwrap()
                .usd
        };
        assert!(close(of("work"), 8.0));
        assert!(close(of("perso"), 4.0));
    }

    #[test]
    fn today_counts_as_what_was_spent_so_far() {
        let now = MON + 3 * DAY + DAY / 4;
        let history = json!({"trails": [{"provider": "codex", "credential": "work", "window": "primary",
            "windowMinutes": WEEK_MINUTES, "resetsAt": iso(MON + 7 * DAY), "samples": [[MON, 0], [now, 10]]}]});
        let rows = export(&[("2026-10-08", Some("d-work"), 12.0)], Some("2026-09-01"));
        let weeks = weeks(&history, &rows, &digests(), &known(), &TimeZone::UTC, now);
        assert!(close(weeks[0].usd, 12.0), "{}", weeks[0].usd);
    }

    #[test]
    fn a_week_with_unpriced_use_of_its_login_says_so() {
        let history = json!({"closed": [closed("work", "primary", WEEK_MINUTES, MON, 40)]});
        let mut rows = export(
            &[
                ("2026-10-06", Some("d-work"), 1.0),
                ("2026-10-07", Some("d-perso"), 1.0),
            ],
            None,
        );
        rows.rows[1].usd = None;
        rows.rows[1].tokens.output = 5;
        let priced = weeks(
            &history,
            &rows,
            &digests(),
            &known(),
            &TimeZone::UTC,
            MON + 30 * DAY,
        );
        assert!(!priced[0].unpriced);
        rows.rows[0].usd = None;
        rows.rows[0].tokens.output = 5;
        let unpriced = weeks(
            &history,
            &rows,
            &digests(),
            &known(),
            &TimeZone::UTC,
            MON + 30 * DAY,
        );
        assert!(unpriced[0].unpriced);
    }

    #[test]
    fn a_week_with_unpriced_use_no_login_claims_says_so() {
        let history = json!({"closed": [closed("work", "primary", WEEK_MINUTES, MON, 40)]});
        let mut rows = export(
            &[
                ("2026-10-06", Some("d-work"), 1.0),
                ("2026-10-07", None, 1.0),
            ],
            None,
        );
        let at = |rows: &_| {
            weeks(
                &history,
                rows,
                &digests(),
                &known(),
                &TimeZone::UTC,
                MON + 30 * DAY,
            )
        };
        assert!(!at(&rows)[0].unattributed_unpriced);
        rows.rows[1].usd = None;
        rows.rows[1].tokens.output = 5;
        let got = at(&rows);
        assert!(got[0].unattributed_unpriced);
        assert!(!got[0].unpriced);
    }

    #[test]
    fn the_fleets_view_is_read_first_and_this_machines_history_without_it() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = dir.path().join("tokengauge-usage.json");
        let own = dir.path().join("tokengauge-window-history.json");
        let fleet = dir.path().join("tokengauge-window-fleet.json");
        std::fs::write(&own, r#"{"from": "own"}"#).unwrap();
        std::fs::write(&fleet, r#"{"from": "fleet"}"#).unwrap();
        assert_eq!(history(&snapshot).unwrap()["from"], "fleet");
        std::fs::remove_file(&fleet).unwrap();
        assert_eq!(history(&snapshot).unwrap()["from"], "own");
    }

    #[test]
    fn a_history_that_cannot_be_read_is_an_error_and_a_missing_one_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = dir.path().join("tokengauge-usage.json");
        assert_eq!(history(&snapshot).unwrap(), Value::Null);
        std::fs::write(dir.path().join("tokengauge-window-history.json"), "{nope").unwrap();
        assert!(
            history(&snapshot)
                .unwrap_err()
                .to_string()
                .contains("does not parse")
        );
    }

    #[test]
    fn a_week_before_the_record_starts_or_of_an_unknown_login_says_so() {
        let history = json!({"closed": [
            closed("work", "primary", WEEK_MINUTES, MON, 40),
            closed("gone", "primary", WEEK_MINUTES, MON, 40)
        ]});
        let weeks = weeks(
            &history,
            &export(&[], Some("2026-10-07")),
            &digests(),
            &known(),
            &TimeZone::UTC,
            MON + 30 * DAY,
        );
        assert!(weeks.iter().all(|w| w.partial));
        let gone = weeks
            .iter()
            .find(|w| w.login.as_deref() == Some("gone"))
            .unwrap();
        assert_eq!(gone.usd_per_percent, None);
    }
}
