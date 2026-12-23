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
//! spend is every model's. Fable has a separate series with only Fable spend.
//! A login whose weekly window moved to another slot
//! keeps the weeks that ended before the move; a week the move cut through
//! is not counted, since its percent covers the whole of it.
//!
//! A week an [`Offer`] began or ended in is cut there, since a percent bought
//! more on one side than on the other. The meter runs on across the cut: the
//! later part counts from the level it stood at.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use crate::logbook::Event;
use inferfolio::snapshot::{Samples, samples};
use inferfolio::usage::export::{Row, UsageExport};
use jiff::Timestamp;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use serde::Serialize;
use serde_json::Value;

const CLOCK_SKEW_MS: u64 = 2_000;
const HOUR_MS: i64 = 3_600_000;
const WEEK_MINUTES: u64 = 10_080;
const FABLE: &str = "claude-weekly-scoped-fable";
/// A dated offer during which Claude counts usage at another rate.
#[derive(Serialize)]
pub struct Offer {
    from: i64,
    until: i64,
    rate: f64,
}

/// <https://support.claude.com/en/articles/19096155-holiday-2026-usage-promotion>,
/// from 2026-12-21T19:00Z to 2027-01-04T00:00Z.
const OFFERS: [Offer; 1] = [Offer {
    from: 1_797_879_600_000,
    until: 1_799_020_800_000,
    rate: 0.5,
}];

/// The offers that change how fast `provider`'s windows fill.
pub fn offers(provider: &str) -> &'static [Offer] {
    if provider == "claude" { &OFFERS } else { &[] }
}

/// The most points the meter may move between the readings either side of a
/// cut: past it, how many fell on which side is a guess.
const CUT_POINTS: u64 = 2;

const FIXED: [&str; 3] = ["primary", "secondary", "tertiary"];

#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct Plan {
    at: i64,
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    weight: Option<f64>,
}

fn plans(window: &Value) -> Vec<Plan> {
    let mut plans: Vec<Plan> = window["plans"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| serde_json::from_value::<Plan>(p.clone()).ok())
        .filter(|p| !p.name.trim().is_empty())
        .collect();
    plans.sort_by_key(|p| p.at);
    plans
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Week {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plans: Vec<Plan>,
    pub provider: String,
    pub login: Option<String>,
    /// The account digest the week's spend was matched by.
    pub account: Option<String>,
    pub opened_at: i64,
    /// When it reset, or now for a week still open.
    pub ends_at: i64,
    pub open: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub missing_final: bool,
    /// A separate series priced only with Claude Fable usage.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub fable: bool,
    /// Weekly points already on the meter at the first reading after a Fable reset.
    pub baseline: Option<u64>,
    /// Spend before the baseline, excluded from both the rate and `usd`.
    pub excluded_usd: f64,
    /// No post-reset reading is available to measure the weekly change.
    pub missing_baseline: bool,
    /// Percent used since the baseline, zero for a fresh allowance.
    pub used: u64,
    /// The meter's own last reading, for a week with a baseline.
    pub meter: Option<u64>,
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
    /// What usage counted for against its usual rate, in a week or a part of
    /// one inside an offer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offer: Option<f64>,
    /// When the whole week opened, for a part of one cut where an offer began
    /// or ended.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub week_opened_at: Option<i64>,
    /// The part ends at such a cut, not at a reset.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub continues: bool,
    /// An offer began or ended in the week, and no reading says at what level,
    /// so it has no rate.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unsplit: bool,
    /// Changes in Claude's shared allowance matched to hourly model spend.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub intervals: Vec<Interval>,
}

/// One weekly window instance as the history file has it.
#[derive(Clone)]
struct Span {
    plans: Vec<Plan>,
    recorded: Option<String>,
    provider: String,
    login: Option<String>,
    digest: Option<String>,
    window: String,
    opened: i64,
    resets: i64,
    used: u64,
    open: bool,
    missing_final: bool,
    samples: Samples,
    closed_readings: Vec<(i64, u64)>,
    seen: Option<i64>,
    carry: bool,
    /// Where the meter stood at `opened`, for a part an offer's end cut off.
    level: Option<u64>,
    week: Option<i64>,
    continues: bool,
    unsplit: bool,
}

fn ms(v: Option<&Value>) -> Option<i64> {
    Some(v?.as_str()?.parse::<Timestamp>().ok()?.as_millisecond())
}

fn spans(history: &History, now: i64) -> Vec<Span> {
    let text = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
    let weekly = |v: &Value| {
        v.get("windowMinutes").and_then(Value::as_u64) == Some(WEEK_MINUTES)
            && v.get("window").and_then(Value::as_str).is_some_and(|w| {
                FIXED.contains(&w)
                    || (v["provider"] == "claude" && matches!(w, FABLE | "Fable only"))
            })
    };
    let list = |k: &str| {
        history
            .data
            .get(k)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|v| weekly(v))
    };
    let window = |v: &Value| {
        text(v, "window").map(|w| {
            if w == "Fable only" {
                FABLE.to_owned()
            } else {
                w
            }
        })
    };
    let mut out = Vec::new();
    for c in list("closed") {
        let (Some(provider), Some(window), Some(opened), Some(resets), Some(used)) = (
            text(c, "provider"),
            window(c),
            ms(c.get("openedAt")),
            ms(c.get("resetsAt")),
            c.get("used").and_then(Value::as_u64),
        ) else {
            continue;
        };
        let samples = samples(c).unwrap_or_default();
        out.push(Span {
            plans: plans(c),
            recorded: c["accountDigest"].as_str().map(str::to_owned),
            provider,
            login: text(c, "credential"),
            digest: text(c, "accountDigest"),
            window,
            opened,
            resets,
            used,
            open: false,
            seen: ms(c.get("seenAt")).or_else(|| samples.last().map(|s| s.0)),
            samples,
            missing_final: false,
            closed_readings: Vec::new(),
            carry: false,
            level: None,
            week: None,
            continues: false,
            unsplit: false,
        });
    }
    for t in list("trails") {
        let (Some(provider), Some(window), Some(resets)) =
            (text(t, "provider"), window(t), ms(t.get("resetsAt")))
        else {
            continue;
        };
        let samples = samples(t).unwrap_or_default();
        let as_of = if provider == "claude" {
            history.written_at.unwrap_or(now).min(now)
        } else {
            now
        };
        if resets <= as_of {
            continue;
        }
        let due = resets - WEEK_MINUTES as i64 * 60_000;
        out.push(Span {
            plans: plans(t),
            recorded: t["accountDigest"].as_str().map(str::to_owned),
            provider,
            login: text(t, "credential"),
            digest: text(t, "accountDigest"),
            window,
            opened: ms(t.get("openedAt")).map_or(due, |at| at.max(due)),
            resets,
            used: samples.last().map_or(0, |s| s.1),
            open: true,
            seen: samples.last().map(|s| s.0),
            samples,
            missing_final: false,
            closed_readings: Vec::new(),
            carry: false,
            level: None,
            week: None,
            continues: false,
            unsplit: false,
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
    if s.provider != "claude" || s.window == FABLE || s.recorded.is_none() || s.recorded != s.digest
    {
        return vec![];
    }
    let mut previous = None;
    let mut out = Vec::new();
    let mut boundary = None;
    for &(at, used) in &s.samples {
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

/// The export lacks what a device spent since it last reported, so the
/// stalest device bounds the hours that can be matched. A device silent for
/// a week is taken to be switched off, or one retired would bound them all.
/// `None` when the export names no device that bounds them.
pub fn matched_until(export: &UsageExport, now: i64) -> Option<i64> {
    let seen = export.generated_at.min(now);
    export
        .devices
        .iter()
        .map(|device| device.reported_at)
        .filter(|at| seen.saturating_sub(*at) <= WEEK_MINUTES as i64 * 60_000)
        .min()
        .map(|at| at.min(seen))
}

impl Span {
    fn same_meter(&self, other: &Self) -> bool {
        self.provider == other.provider
            && self.login == other.login
            && self.digest == other.digest
            && self.window == other.window
    }

    fn ends_at(&self, following: Option<&Self>, written_at: Option<i64>, now: i64) -> i64 {
        let next = following.filter(|n| self.same_meter(n)).map(|n| n.opened);
        if self.open {
            now.min(self.resets)
        } else if self.provider == "claude"
            && next.is_none()
            && let Some((last, written)) = self.seen.zip(written_at)
            && self.opened <= last
            && last <= written
            && written < self.resets
        {
            last
        } else {
            next.map_or(self.resets, |n| n.min(self.resets))
        }
    }

    fn same_deadline(&self, next: &Self) -> bool {
        self.resets.abs_diff(next.resets) <= CLOCK_SKEW_MS
    }

    fn merge_week(&mut self, next: &mut Self) -> bool {
        let full = |s: &Self| s.resets.checked_sub(s.opened) == Some(WEEK_MINUTES as i64 * 60_000);
        if self.provider != "claude"
            || !self.same_meter(next)
            || self.recorded.is_none()
            || next.recorded.is_none()
            || !self.same_deadline(next)
            || !full(self)
            || !full(next)
        {
            return false;
        }
        let earlier = if next.seen > self.seen {
            &*self
        } else {
            &*next
        };
        if !earlier.open
            && let Some(at) = earlier.seen
        {
            self.closed_readings.push((at, earlier.used));
        }
        if next.seen > self.seen {
            self.seen = next.seen;
            self.used = next.used;
            self.open = next.open;
        } else if next.seen == self.seen {
            self.used = self.used.max(next.used);
            self.open &= next.open;
        }
        self.plans.append(&mut next.plans);
        self.plans.sort_by_key(|p| p.at);
        self.samples.append(&mut next.samples);
        self.samples
            .sort_unstable_by_key(|&(at, used)| (at, std::cmp::Reverse(used)));
        self.samples.dedup_by_key(|s| s.0);
        true
    }

    fn trim_overlap(&mut self, next: &mut Self) {
        if self.provider != "claude" || !self.same_meter(next) || self.opened >= next.opened {
            return;
        }
        self.open = false;
        if !self.same_deadline(next) {
            return;
        }
        let cut = self.plans.partition_point(|p| p.at <= next.opened);
        next.plans.extend(self.plans.drain(cut..));
        next.plans.sort_by_key(|p| p.at);
        // A peer may have kept polling the original week through a refill.
        let cutoff = next
            .samples
            .first()
            .map_or(next.opened, |s| s.0.saturating_sub(1));
        if self
            .seen
            .is_none_or(|last| last <= next.opened || last <= cutoff)
        {
            return;
        }
        self.samples.retain(|s| s.0 <= next.opened);
        self.closed_readings.retain(|s| s.0 <= next.opened);
        let last = self.last_reading();
        self.seen = last.map(|s| s.0);
        self.used = last.map_or(0, |s| s.1);
    }

    fn last_reading(&self) -> Option<(i64, u64)> {
        self.samples
            .last()
            .copied()
            .max(self.closed_readings.iter().copied().max())
    }

    fn refilled_at(&self, next: &Self, at: i64, before: Option<u64>) -> bool {
        let Some(first) = next.samples.first().map(|s| s.0).or(next.seen) else {
            return false;
        };
        let last = self.seen.unwrap_or(next.opened);
        let observed = self.seen == Some(next.opened)
            || next.opened == at
            || (self.same_deadline(next) && next.opened <= at && last < first);
        // A peer can see the drop while the redemption response is in flight.
        let in_flight = before == Some(self.used)
            && at.abs_diff(first) <= CLOCK_SKEW_MS
            && next.samples.first().is_some_and(|s| s.1 < self.used);
        self.same_meter(next)
            && self.opened < at
            && at < self.resets
            && next.opened < self.resets
            && observed
            && last <= at
            && (at <= first || in_flight)
    }

    fn split_at(&mut self, at: i64, before: Option<u64>, carry: bool) -> Self {
        let cut = self.samples.partition_point(|s| s.0 < at);
        let samples = self.samples.split_off(cut);
        let closed_readings = self.closed_readings.extract_if(.., |s| s.0 >= at).collect();
        // A closed window retains its final reading after the samples expire.
        let last = self.seen.map(|seen| (seen, self.used));
        let after = last.filter(|(seen, _)| *seen >= at);
        let prior = last
            .filter(|(seen, _)| *seen < at)
            .or_else(|| self.last_reading());
        let new = Self {
            plans: self
                .plans
                .split_off(self.plans.partition_point(|p| p.at < at)),
            used: after.map_or(0, |s| s.1),
            seen: after.map(|s| s.0),
            samples,
            closed_readings,
            opened: at,
            carry,
            level: None,
            ..self.clone()
        };
        self.open = false;
        self.resets = at;
        self.seen = prior.map(|s| s.0);
        self.used = before.or_else(|| prior.map(|s| s.1)).unwrap_or(0);
        new
    }
}

fn reconcile_windows(spans: &mut Vec<Span>) {
    spans.dedup_by(|next, prior| prior.merge_week(next));
    for i in 1..spans.len() {
        let (prior, following) = spans.split_at_mut(i);
        prior[i - 1].trim_overlap(&mut following[0]);
    }

    let mut cleared = std::collections::HashSet::new();
    let mut remainders = Vec::new();
    for (i, pair) in spans.windows(2).enumerate() {
        let (old, new) = (&pair[0], &pair[1]);
        let Some(&(at, used)) = new.samples.first() else {
            continue;
        };
        if new.provider != "claude"
            || new.digest.is_none()
            || !old.same_meter(new)
            || !old.same_deadline(new)
            || used >= old.used
        {
            continue;
        }
        let key = (new.login.clone(), new.digest.clone(), new.opened, at);
        if new.window == FABLE && used == 0 {
            cleared.insert(key);
        } else if new.window != FABLE && used > 0 {
            remainders.push((i + 1, key));
        }
    }
    for (i, key) in remainders {
        spans[i].carry = cleared.contains(&key);
    }
}

/// Reconcile a confirmed reset with the observed drop. If polling missed
/// the drop entirely, split the samples ourselves, even before the next fetch.
fn apply_resets(spans: &mut Vec<Span>, events: &[Event], now: i64) {
    for e in events.iter().filter(|e| e.at <= now && e.confirmed_reset()) {
        let matches_login = |s: &Span| {
            s.provider == "claude"
                && s.login.is_some()
                && s.login == e.name
                && e.reset
                    .as_ref()
                    .is_none_or(|r| s.digest.as_ref() == Some(&r.account))
        };
        // Older log entries did not name the grant. Only move a boundary
        // corroborated by the history, never invent a reset from that log.
        let legacy = e.reset.is_none();
        let kind = if let Some(reset) = &e.reset {
            reset.kind.as_str()
        } else {
            let paired = spans.windows(2).any(|p| {
                matches_login(&p[0]) && p[0].window == FABLE && p[0].refilled_at(&p[1], e.at, None)
            });
            if paired { "fable" } else { "weekly" }
        };
        if !matches!(kind, "weekly" | "full" | "fable") {
            continue;
        }
        let clears = e
            .reset
            .as_ref()
            .map(|r| r.clears.as_slice())
            .unwrap_or_default();
        let clears_weekly = clears.iter().any(|k| k == "seven_day");
        let clears_fable = clears.iter().any(|k| k == "seven_day_overage_included");
        for fable in [false, true] {
            let affected = kind == "fable"
                || if fable {
                    clears_fable
                } else {
                    clears.is_empty() || clears_weekly
                };
            if !affected {
                continue;
            }
            let matches = |s: &Span| matches_login(s) && (s.window == FABLE) == fable;
            if spans.iter().any(|s| matches(s) && s.resets == e.at) {
                continue;
            }
            let before = e
                .reset
                .as_ref()
                .and_then(|r| if fable { r.fable } else { r.weekly });
            let carry = !fable && kind == "fable" && !clears_weekly;
            if let Some(i) = spans
                .windows(2)
                .position(|p| matches(&p[0]) && p[0].refilled_at(&p[1], e.at, before))
            {
                let (prior, following) = spans.split_at_mut(i + 1);
                let (old, new) = (&mut prior[i], &mut following[0]);
                let cut = new.plans.partition_point(|p| p.at < e.at);
                old.plans.extend(new.plans.drain(..cut));
                old.plans.sort_by_key(|p| p.at);
                if let Some(used) = before {
                    old.used = used;
                }
                old.resets = e.at;
                new.opened = e.at;
                new.carry = carry;
                continue;
            }
            if legacy {
                continue;
            }
            let Some(i) = spans
                .iter()
                .rposition(|s| matches(s) && s.opened < e.at && e.at < s.resets)
            else {
                continue;
            };
            let new = spans[i].split_at(e.at, before, carry);
            spans.insert(i + 1, new);
        }
    }
}

/// Where the meter stood at `at`, and whether that is a reading rather than an
/// estimate from the ones either side. `None` when they are missing or too far
/// apart to say.
fn level_at(s: &Span, at: i64, offer: &Offer) -> Option<(u64, bool)> {
    let origin = (s.opened, s.level.unwrap_or(0));
    let known = (!s.carry || s.level.is_some()).then_some(origin);
    let (t0, u0) = s
        .samples
        .iter()
        .copied()
        .take_while(|(t, _)| *t <= at)
        .last()
        .or(known)?;
    if t0 == at {
        return Some((u0, true));
    }
    let &(t1, u1) = s.samples.iter().find(|(t, _)| *t > at)?;
    let rise = u1.checked_sub(u0).filter(|n| *n <= CUT_POINTS)?;
    let (before, after) = ((at - t0) as f64, (t1 - at) as f64);
    let (before, after) = if at == offer.from {
        (before, after * offer.rate)
    } else {
        (before * offer.rate, after)
    };
    let level = u0 + (rise as f64 * before / (before + after)).round() as u64;
    Some((level, rise == 0))
}

/// Cuts Claude's weeks where an offer began or ended.
fn apply_offers(spans: &mut Vec<Span>, written_at: Option<i64>, now: i64) {
    for offer in &OFFERS {
        for at in [offer.from, offer.until] {
            let mut i = 0;
            while i < spans.len() {
                let s = &spans[i];
                let end = s.ends_at(spans.get(i + 1), written_at, now).min(now);
                if s.provider == "claude" && s.opened < at && at < end {
                    if let Some((level, read)) = level_at(s, at, offer).filter(|_| !s.unsplit) {
                        let mut new = spans[i].split_at(at, Some(level), false);
                        new.level = Some(level);
                        // The plan runs on across the cut too, and it is
                        // recorded where it was seen, not in every part.
                        if new.plans.first().is_none_or(|p| p.at > at)
                            && let Some(plan) = spans[i].plans.last()
                        {
                            new.plans.insert(0, Plan { at, ..plan.clone() });
                        }
                        // The hours either side of the cut both end on a
                        // reading there, and only on a reading.
                        if read {
                            spans[i].samples.push((at, level));
                            if new.samples.first().is_none_or(|(t, _)| *t > at) {
                                new.samples.insert(0, (at, level));
                            }
                        }
                        let week = spans[i].week.unwrap_or(spans[i].opened);
                        (spans[i].week, new.week) = (Some(week), Some(week));
                        spans[i].continues = true;
                        spans.insert(i + 1, new);
                        i += 1;
                    } else {
                        spans[i].unsplit = true;
                    }
                }
                i += 1;
            }
        }
    }
}

/// The weeks of every login, newest first. A week's login is the one `known`
/// maps the account digest TokenGauge recorded with it to, else the one
/// `digests` gives its provider and name: a name the store reused for another
/// account names the stored one.
pub fn weeks(
    history: &History,
    events: &[Event],
    export: &UsageExport,
    digests: &HashMap<(String, String), String>,
    known: &HashMap<String, String>,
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
        s.recorded = s.recorded.take().and_then(|d| known.get(&d).cloned());
        s.digest = s.recorded.clone().or(named);
    }
    let slot = |w: &str| FIXED.iter().position(|f| *f == w).unwrap_or(FIXED.len());
    let shadowed: Vec<bool> = spans
        .iter()
        .map(|s| {
            spans.iter().any(|t| {
                (&t.provider, &t.login, &t.digest) == (&s.provider, &s.login, &s.digest)
                    && s.window != FABLE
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
    reconcile_windows(&mut spans);
    apply_resets(&mut spans, events, now);
    for span in &mut spans {
        span.missing_final = span.open && span.resets <= now;
    }
    apply_offers(&mut spans, history.written_at, now);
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
    let whole = matched_until(export, now).unwrap_or(seen);
    let mut out = Vec::new();
    for (i, s) in spans.iter().enumerate() {
        let ends = s.ends_at(spans.get(i + 1), history.written_at, now);
        let digest = s.digest.as_ref();
        let fable = s.window == FABLE;
        // A Fable grant refunds only Fable's share of the weekly meter.
        // Match both dollars and points from the first known weekly level.
        let baseline = match s.level {
            Some(level) => Some((s.opened, level)),
            None => s.carry.then(|| s.samples.first().copied()).flatten(),
        };
        let (start_at, used) = match baseline {
            Some((at, n)) if n > 0 => (at.max(s.opened), s.used.saturating_sub(n)),
            None if s.carry => (s.opened, 0),
            _ => (s.opened, s.used),
        };
        let mut excluded_usd = 0.0;
        let (mut usd, mut unattributed, mut unpriced, mut nobody_unpriced) =
            (0.0, 0.0, false, false);
        let mut matched = intervals(
            s,
            start_at.max(covers_from.unwrap_or(i64::MAX)),
            ends.min(whole),
        );
        for (row, stretch) in export.rows.iter().zip(&stretches) {
            let Some((start, end)) = *stretch else {
                continue;
            };
            if row.provider != s.provider
                || (fable && row.model != "claude-fable" && !row.model.starts_with("claude-fable-"))
            {
                continue;
            }
            let length = end.min(seen).saturating_sub(start);
            let until = end.min(ends).min(seen);
            let overlap = (until - start.max(start_at)).max(0);
            if start_at > s.opened
                && digest.is_some()
                && row.login.as_ref() == digest
                && let Some(cost) = row.usd
            {
                let excluded = (until.min(start_at) - start.max(s.opened)).max(0);
                if excluded > 0 {
                    excluded_usd += cost.total() * excluded as f64 / length as f64;
                }
            }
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
            let share = cost.total() * overlap as f64 / length.max(overlap) as f64;
            match (&row.login, digest) {
                (None, _) => unattributed += share,
                (Some(l), Some(d)) if l == d => usd += share,
                _ => {}
            }
        }
        matched.retain(|i| !i.incomplete && !i.usd.is_empty());
        let mut plans = s.plans.clone();
        plans.dedup_by(|a, b| a.name == b.name && a.weight == b.weight);
        let mixed = plans.len() > 1;
        let missing_final = s.missing_final;
        if mixed || missing_final {
            matched.clear();
        }
        out.push(Week {
            plans,
            intervals: matched,
            provider: s.provider.clone(),
            login: s.login.clone(),
            account: s.digest.clone(),
            opened_at: s.opened,
            ends_at: ends,
            open: s.open && !missing_final,
            missing_final,
            fable,
            baseline: baseline.map(|(_, n)| n),
            missing_baseline: s.carry && baseline.is_none(),
            excluded_usd,
            used,
            meter: baseline.map(|_| s.used),
            usd,
            usd_per_percent: (!missing_final
                && !mixed
                && !s.unsplit
                && used > 0
                && digest.is_some())
            .then(|| usd / used as f64),
            unattributed_usd: unattributed,
            partial: covers_from.is_none_or(|from| from > s.opened),
            unpriced,
            unattributed_unpriced: nobody_unpriced,
            offer: OFFERS
                .iter()
                .find(|o| s.provider == "claude" && o.from <= s.opened && ends <= o.until)
                .map(|o| o.rate),
            week_opened_at: s.week,
            continues: s.continues,
            unsplit: s.unsplit,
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

#[derive(Debug, Default)]
pub struct History {
    data: Value,
    written_at: Option<i64>,
}

pub fn history(snapshot: &Path) -> anyhow::Result<History> {
    for path in history_paths(snapshot) {
        let file = match std::fs::File::open(&path) {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(anyhow::anyhow!("{} could not be read: {e}", path.display())),
        };
        let written_at = file
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| Timestamp::try_from(at).ok())
            .map(|at| at.as_millisecond());
        let text = std::io::read_to_string(file)
            .map_err(|e| anyhow::anyhow!("{} could not be read: {e}", path.display()))?;
        let data = serde_json::from_str(&text)
            .map_err(|e| anyhow::anyhow!("{} does not parse: {e}", path.display()))?;
        return Ok(History { data, written_at });
    }
    Ok(History::default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logbook::Kind;
    use serde_json::json;

    const DAY: i64 = 86_400_000;
    const HOUR: i64 = 3_600_000;
    // 2026-10-05T00:00:00Z, a Monday.
    const MON: i64 = 1_791_158_400_000;

    fn weeks(
        data: &Value,
        events: &[Event],
        export: &UsageExport,
        digests: &HashMap<(String, String), String>,
        known: &HashMap<String, String>,
        tz: &TimeZone,
        now: i64,
    ) -> Vec<Week> {
        let history = History {
            data: data.clone(),
            written_at: Some(now),
        };
        super::weeks(&history, events, export, digests, known, tz, now)
    }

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

    fn known() -> HashMap<String, String> {
        digests().into_values().map(|d| (d.clone(), d)).collect()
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
        let weeks = weeks(
            &history,
            &[],
            &rows,
            &HashMap::new(),
            &known(),
            &TimeZone::UTC,
            MON + 8 * DAY,
        );
        assert_eq!(weeks.len(), 2);
        assert!(weeks.iter().any(|w| w.fable && w.intervals.is_empty()));
        weeks.into_iter().find(|w| !w.fable).unwrap()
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
    fn model_spend_stops_where_the_stalest_device_not_silent_for_a_week_last_reported() {
        let samples = json!([
            [MON, 0],
            [MON + HOUR, 4],
            [MON + 2 * HOUR, 8],
            [MON + 3 * HOUR, 12]
        ]);
        let mut rows = hourly(&[
            (MON, Some("d-work"), 20.0),
            (MON + HOUR, Some("d-work"), 20.0),
            (MON + 2 * HOUR, Some("d-work"), 20.0),
        ]);
        rows.generated_at = MON + 7 * DAY + HOUR;
        let mut matched = |reported: &[i64]| {
            rows.devices = reported
                .iter()
                .map(|at| serde_json::from_value(json!({"reportedAt": at})).unwrap())
                .collect();
            claude_week(samples.clone(), rows.clone()).intervals.len()
        };
        assert_eq!(matched(&[]), 3);
        assert_eq!(matched(&[MON + 3 * HOUR]), 3);
        assert_eq!(matched(&[MON + 3 * HOUR - 1]), 2);
        assert_eq!(
            matched(&[MON + 3 * HOUR, MON + 2 * HOUR, MON + 4 * HOUR]),
            2
        );
        assert_eq!(matched(&[MON + HOUR]), 1);
        assert_eq!(matched(&[MON + HOUR - 1]), 3);
        assert_eq!(matched(&[MON + HOUR - 1, MON + 2 * HOUR]), 2);
        assert_eq!(matched(&[MON + 9 * DAY]), 3);
    }

    #[test]
    fn matched_hours_have_an_end_only_when_the_export_names_a_device_that_counts() {
        let mut rows = hourly(&[]);
        rows.generated_at = MON;
        let mut until = |reported: &[i64], now: i64| {
            rows.devices = reported
                .iter()
                .map(|at| serde_json::from_value(json!({"reportedAt": at})).unwrap())
                .collect();
            matched_until(&rows, now)
        };
        assert_eq!(until(&[], MON + DAY), None);
        assert_eq!(until(&[MON - 8 * DAY], MON + DAY), None);
        assert_eq!(
            until(&[MON - 8 * DAY, MON - HOUR, MON + HOUR], MON + DAY),
            Some(MON - HOUR)
        );
        assert_eq!(until(&[MON + HOUR], MON + DAY), Some(MON));
        assert_eq!(until(&[MON + HOUR], MON - DAY), Some(MON - DAY));
    }

    #[test]
    fn model_spend_needs_the_recorded_account_even_when_the_week_can_fall_back_to_a_name() {
        let mut rows = hourly(&[(MON, Some("d-work"), 10.0)]);
        rows.rows[0].provider = "claude".into();
        let mut history = json!({"trails": [{"provider": "claude", "credential": "work",
            "accountDigest": "forgotten", "window": "secondary", "windowMinutes": WEEK_MINUTES,
            "resetsAt": iso(MON + 7 * DAY), "samples": [[MON, 0], [MON + HOUR, 5]]}]});
        let named = HashMap::from([(("claude".into(), "work".into()), "d-work".into())]);
        let open = |h: &Value| {
            weeks(
                h,
                &[],
                &rows,
                &named,
                &known(),
                &TimeZone::UTC,
                MON + 2 * HOUR,
            )
        };
        assert_eq!(open(&history)[0].usd, 10.0);
        assert!(open(&history)[0].intervals.is_empty());
        history["trails"][0]["accountDigest"] = json!("d-work");
        assert_eq!(open(&history)[0].intervals[0].used, 5);
    }

    #[test]
    fn model_spend_follows_a_week_recorded_under_an_alias_of_its_login() {
        let mut rows = hourly(&[(MON, Some("d-work"), 10.0)]);
        rows.rows[0].provider = "claude".into();
        let history = json!({"trails": [{"provider": "claude", "credential": "work",
            "accountDigest": "d-bare", "window": "secondary", "windowMinutes": WEEK_MINUTES,
            "resetsAt": iso(MON + 7 * DAY), "samples": [[MON, 0], [MON + HOUR, 5]]}]});
        let mut known = known();
        known.insert("d-bare".into(), "d-work".into());

        let got = weeks(
            &history,
            &[],
            &rows,
            &HashMap::new(),
            &known,
            &TimeZone::UTC,
            MON + 2 * HOUR,
        );

        assert_eq!(got[0].account.as_deref(), Some("d-work"));
        assert_eq!(got[0].intervals[0].used, 5);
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
            &[],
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
            &[],
            &rows,
            &HashMap::new(),
            &known(),
            &TimeZone::UTC,
            MON + 10 * DAY,
        );
        assert_eq!(weeks[0].intervals.len(), 168);
    }

    #[test]
    fn a_plan_change_keeps_spend_but_has_no_weekly_rate() {
        let mut old = closed("work", "secondary", WEEK_MINUTES, MON, 40);
        old["plans"] = json!([
            {"at": MON + HOUR, "name":"Plus", "weight":1},
            {"at": MON + 2 * HOUR, "name":"Plus", "weight":1},
            {"at": MON + 3 * HOUR, "name":"Pro", "weight":20}
        ]);
        let mut current = closed("work", "secondary", WEEK_MINUTES, MON + 7 * DAY, 10);
        current["samples"] = json!([[MON + 8 * DAY, 10]]);
        current["plans"] = json!([{}, {"at": MON + 8 * DAY, "name":"Pro", "weight":20}]);
        let history = json!({"closed":[old], "trails":[current]});
        let rows = export(
            &[
                ("2026-10-05", Some("d-work"), 50.),
                ("2026-10-12", Some("d-work"), 30.),
            ],
            Some("2026-09-01"),
        );
        let got = weeks(
            &history,
            &[],
            &rows,
            &digests(),
            &known(),
            &TimeZone::UTC,
            MON + 9 * DAY,
        );
        assert_eq!(got[0].plans[0].name, "Pro");
        assert_eq!(got[0].usd_per_percent, Some(3.));
        assert_eq!(got[1].plans.len(), 2);
        assert_eq!(
            (got[1].usd, got[1].used, got[1].usd_per_percent),
            (50., 40, None)
        );
        let history = History {
            data: history,
            written_at: Some(MON + 9 * DAY),
        };
        let mut span = spans(&history, MON + 9 * DAY).remove(0);
        let after = span.split_at(MON + 3 * HOUR, None, false);
        assert_eq!(after.plans[0].name, "Pro");
        assert!(span.plans.iter().all(|p| p.name == "Plus"));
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
            &[],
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
        let weeks = weeks(
            &history,
            &[],
            &rows,
            &digests(),
            &known(),
            &TimeZone::UTC,
            now,
        );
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
        let weeks = weeks(
            &history,
            &[],
            &rows,
            &digests(),
            &known(),
            &TimeZone::UTC,
            now,
        );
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
            let weeks = weeks(
                &history,
                &[],
                &rows,
                &digests(),
                &known(),
                &TimeZone::UTC,
                now,
            );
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
        let weeks = weeks(
            &history,
            &[],
            &rows,
            &digests(),
            &known(),
            &TimeZone::UTC,
            now,
        );
        assert_eq!(weeks.len(), 2);
        let (open, shut) = (&weeks[0], &weeks[1]);
        assert!(open.open && open.opened_at == reset && open.used == 10);
        assert!(close(open.usd, 6.0), "{}", open.usd);
        assert_eq!((shut.opened_at, shut.ends_at, shut.used), (MON, reset, 90));
        assert!(close(shut.usd, 7.0), "{}", shut.usd);
    }

    fn reset_event(at: i64, kind: &str) -> Event {
        let mut event = Event::new(Kind::Reset, true, "claude/work: banked reset reset")
            .about("claude", Some("work"));
        event.at = at;
        event.reset = Some(crate::logbook::Reset {
            kind: kind.into(),
            account: "d-work".into(),
            clears: vec![],
            weekly: Some(52),
            fable: Some(96),
        });
        event
    }

    fn claude_weeks(history: &Value, events: &[Event], rows: &UsageExport) -> Vec<Week> {
        weeks(
            history,
            events,
            rows,
            &HashMap::from([(("claude".into(), "work".into()), "d-work".into())]),
            &known(),
            &TimeZone::UTC,
            MON + 2 * DAY,
        )
    }

    /// The weeks of one Claude login open across `at`, two days into a week
    /// with a dollar an hour from a day before `at` to a day after it.
    fn across(provider: &str, at: i64, samples: &[(i64, u64)], open: bool) -> Vec<Week> {
        let opened = at - 2 * DAY;
        let samples: Vec<_> = samples.iter().map(|(h, n)| (at + h * HOUR, *n)).collect();
        let used = samples.last().map_or(40, |s| s.1);
        let window = json!({"provider": provider, "credential": "work", "window": "secondary",
            "accountDigest": "d-work",
            "windowMinutes": WEEK_MINUTES, "openedAt": iso(opened), "resetsAt": iso(opened + 7 * DAY),
            "seenAt": iso(at + DAY), "used": used, "samples": samples});
        let history = json!({if open { "trails" } else { "closed" }: [window]});
        let spent: Vec<_> = (-24..24)
            .map(|h| (at + h * HOUR, Some("d-work"), 1.0))
            .collect();
        let mut rows = hourly(&spent);
        for row in &mut rows.rows {
            row.provider = provider.into();
        }
        let now = if open { at + DAY } else { opened + 8 * DAY };
        let digests = HashMap::from([((provider.into(), "work".into()), "d-work".into())]);
        let mut weeks = weeks(
            &history,
            &[],
            &rows,
            &digests,
            &known(),
            &TimeZone::UTC,
            now,
        );
        weeks.reverse();
        weeks
    }

    #[test]
    fn an_offer_cannot_change_the_rate_of_a_week_already_closed() {
        let at = OFFERS[0].from;
        let mut week = closed("work", "secondary", WEEK_MINUTES, at - 2 * DAY, 25);
        week["provider"] = json!("claude");
        week["accountDigest"] = json!("d-work");
        let mut rows = hourly(&[(at - 2 * DAY, Some("d-work"), 50.)]);
        rows.rows[0].provider = "claude".into();
        let got = weeks(
            &json!({"closed":[week]}),
            &[],
            &rows,
            &HashMap::new(),
            &known(),
            &TimeZone::UTC,
            at + HOUR,
        );
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].ends_at, at - DAY);
        assert_eq!(got[0].usd_per_percent, Some(2.));
        assert!(!got[0].unsplit);
    }

    #[test]
    fn a_week_is_cut_where_an_offer_begins_and_where_it_ends() {
        let [offer] = &OFFERS;
        for open in [false, true] {
            for (at, rates) in [
                (offer.from, [None, Some(offer.rate)]),
                (offer.until, [Some(offer.rate), None]),
            ] {
                let weeks = across("claude", at, &[(-24, 0), (-1, 24), (1, 24), (24, 36)], open);
                let [before, after] = weeks.as_slice() else {
                    panic!("{weeks:?}")
                };
                assert_eq!((before.ends_at, after.opened_at), (at, at));
                assert_eq!((before.used, after.used), (24, 12));
                assert_eq!((after.baseline, after.meter), (Some(24), Some(36)));
                assert_eq!([before.offer, after.offer], rates);
                assert_eq!([before.open, after.open], [false, open]);
                assert_eq!(
                    [before.week_opened_at, after.week_opened_at],
                    [Some(at - 2 * DAY); 2]
                );
                assert!(before.continues && !after.continues);
                assert!(!before.unsplit && !after.unsplit);
                assert!(close(before.usd_per_percent.unwrap(), 1.0));
                assert!(close(after.usd_per_percent.unwrap(), 2.0));
                assert!(close(after.excluded_usd, 0.0));
            }
        }
    }

    #[test]
    fn the_plan_runs_on_across_a_cut() {
        let [offer] = &OFFERS;
        let plan = |hours: i64, name: &str| json!({"at": offer.from + hours * HOUR, "name": name});
        let names = |plans: Value| {
            let mut history = json!({"closed": [], "trails": [{"provider": "claude",
                "credential": "work", "accountDigest": "d-work", "window": "secondary",
                "windowMinutes": WEEK_MINUTES, "openedAt": iso(offer.from - 2 * DAY),
                "resetsAt": iso(offer.from + 5 * DAY),
                "samples": [[offer.from - HOUR, 24], [offer.from + HOUR, 24]]}]});
            history["trails"][0]["plans"] = plans;
            let history = History {
                data: history,
                written_at: Some(offer.from + DAY),
            };
            let mut spans = spans(&history, offer.from + DAY);
            apply_offers(&mut spans, history.written_at, offer.from + DAY);
            spans
                .iter()
                .map(|s| s.plans.iter().map(|p| p.name.clone()).collect::<Vec<_>>())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(json!([plan(-30, "Max")])), [["Max"], ["Max"]]);
        assert_eq!(names(json!([plan(3, "Max")])), [vec![], vec!["Max"]]);
        assert_eq!(
            names(json!([plan(-30, "Pro"), plan(3, "Max")])),
            [vec!["Pro"], vec!["Pro", "Max"]]
        );
        assert_eq!(names(json!([])), [Vec::<String>::new(), vec![]]);
    }

    #[test]
    fn a_small_rise_across_a_cut_falls_by_the_rate_on_each_side() {
        let [offer] = &OFFERS;
        // Two hours before at the usual rate, two after at half of it.
        let weeks = across("claude", offer.from, &[(-2, 10), (2, 12), (24, 20)], true);
        assert_eq!((weeks[0].used, weeks[1].used), (11, 9));
    }

    #[test]
    fn a_first_reading_after_a_cut_is_read_against_the_empty_meter_the_week_opened_with() {
        let [offer] = &OFFERS;
        let weeks = across("claude", offer.from, &[(1, 2), (24, 10)], true);
        assert_eq!((weeks[0].used, weeks[1].used), (2, 8));
        let [week] = &across("claude", offer.from, &[(1, 3), (24, 10)], true)[..] else {
            panic!()
        };
        assert!(week.unsplit && week.usd_per_percent.is_none());
    }

    #[test]
    fn a_cut_no_reading_places_leaves_the_week_whole_and_without_a_rate() {
        let [offer] = &OFFERS;
        for samples in [&[(-10, 10), (10, 20)][..], &[], &[(-10, 10)]] {
            let weeks = across("claude", offer.from, samples, false);
            let [week] = weeks.as_slice() else {
                panic!("{weeks:?}")
            };
            assert!(week.unsplit && week.week_opened_at.is_none() && week.offer.is_none());
            assert_eq!(week.usd_per_percent, None);
            assert!(close(week.usd, 48.0));
        }
    }

    #[test]
    fn a_reading_at_the_cut_needs_none_near_it() {
        let [offer] = &OFFERS;
        for (samples, used) in [(&[(0, 24), (1, 30)][..], (24, 6)), (&[(0, 24)], (24, 0))] {
            let weeks = across("claude", offer.from, samples, true);
            assert_eq!((weeks[0].used, weeks[1].used), used);
        }
    }

    #[test]
    fn the_hours_beside_a_cut_keep_their_intervals_when_the_level_was_read() {
        let [offer] = &OFFERS;
        let hours = |samples: &[(i64, u64)]| {
            across("claude", offer.from, samples, true)
                .iter()
                .map(|w| {
                    w.intervals
                        .iter()
                        .map(|i| {
                            (
                                (i.from - offer.from) / HOUR,
                                (i.until - offer.from) / HOUR,
                                i.used,
                            )
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(
            hours(&[(-1, 20), (0, 24), (1, 25)]),
            [vec![(-1, 0, 4)], vec![(0, 1, 1)]]
        );
        assert_eq!(
            hours(&[(-1, 24), (1, 24)]),
            [vec![(-1, 0, 0)], vec![(0, 1, 0)]]
        );
        // An estimated level bounds no interval.
        assert_eq!(hours(&[(-1, 24), (1, 26)]), [vec![], vec![]]);
    }

    #[test]
    fn another_provider_s_week_is_not_cut() {
        let [offer] = &OFFERS;
        let weeks = across("codex", offer.from, &[(-1, 24), (1, 24)], false);
        assert_eq!(weeks.len(), 1);
        assert!(!weeks[0].unsplit && weeks[0].offer.is_none());
    }

    #[test]
    fn a_week_whole_inside_an_offer_is_marked_and_not_a_part() {
        let [offer] = &OFFERS;
        let weeks = across("claude", offer.from + 3 * DAY, &[(-1, 24), (1, 24)], false);
        assert_eq!(weeks.len(), 1);
        assert_eq!(
            (weeks[0].offer, weeks[0].week_opened_at),
            (Some(offer.rate), None)
        );
    }

    #[test]
    fn fleet_aliases_share_one_week_even_when_their_timestamps_differ() {
        let week = |id, opened, seen, used| {
            json!({"provider":"claude","credential":"work",
            "accountDigest":id,"window":"secondary","windowMinutes":WEEK_MINUTES,
            "openedAt":iso(opened),"resetsAt":iso(opened+7*DAY),"seenAt":iso(seen),
            "used":used,"samples":[[seen,used]]})
        };
        let history = json!({"closed":[
            week("bare",MON-15,MON+HOUR,100),
            week("d-work",MON+110,MON+DAY,99),
            week("other",MON,MON+HOUR,17)
        ]});
        let mut rows = hourly(&[(MON, Some("d-work"), 33.0)]);
        rows.rows[0].provider = "claude".into();
        let mut ids = known();
        ids.insert("bare".into(), "d-work".into());
        ids.insert("other".into(), "other".into());
        let got = weeks(
            &history,
            &[],
            &rows,
            &HashMap::new(),
            &ids,
            &TimeZone::UTC,
            MON + 8 * DAY,
        );
        assert_eq!(got.len(), 2);
        let work = got
            .iter()
            .find(|w| w.account.as_deref() == Some("d-work"))
            .unwrap();
        assert_eq!((work.opened_at, work.used, work.usd), (MON - 15, 99, 33.0));
        assert!(got.iter().any(|w| w.used == 17));
    }

    #[test]
    fn fleet_aliases_preserve_plan_changes_in_time_order() {
        let week = |at, name| {
            json!({"provider":"claude","credential":"work","accountDigest":"d-work",
                "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
                "resetsAt":iso(MON+7*DAY),"seenAt":iso(at),"used":50,
                "plans":[{"at":at,"name":name}]})
        };
        let early = week(MON + HOUR, "Pro");
        let later = week(MON + 2 * HOUR, "Max");
        let mut rows = hourly(&[(MON, Some("d-work"), 33.0)]);
        rows.rows[0].provider = "claude".into();
        for pair in [[&early, &later], [&later, &early]] {
            let got = claude_weeks(&json!({"closed":pair}), &[], &rows);
            assert_eq!(got.len(), 1);
            let w = &got[0];
            assert_eq!((w.usd, w.usd_per_percent), (33., None));
            let names: Vec<_> = w.plans.iter().map(|p| p.name.as_str()).collect();
            assert_eq!(names, ["Pro", "Max"]);
        }
    }

    #[test]
    fn fleet_simultaneous_readings_agree_with_the_last_interval() {
        let week = |used| {
            json!({"provider":"claude","credential":"work","accountDigest":"d-work",
            "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
            "resetsAt":iso(MON+7*DAY),"seenAt":iso(MON+HOUR),"used":used,
            "samples":[[MON,0],[MON+HOUR,used]]})
        };
        let mut rows = hourly(&[(MON, Some("d-work"), 40.0)]);
        rows.rows[0].provider = "claude".into();
        for pair in [[week(10), week(20)], [week(20), week(10)]] {
            let got = claude_weeks(&json!({"closed":pair}), &[], &rows);
            assert_eq!(got.len(), 1);
            let w = &got[0];
            assert_eq!(
                (w.used, w.intervals[0].used, w.usd_per_percent),
                (20, 20, Some(2.0))
            );
        }
    }

    #[test]
    fn fleet_stale_trail_cannot_reopen_a_closed_week_or_repeat_refill_spend() {
        let at = MON + DAY;
        let old = json!({"provider":"claude","credential":"work","accountDigest":"d-work",
            "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
            "resetsAt":iso(MON+7*DAY),"seenAt":iso(at),"used":60,"samples":[[at,60]]});
        let trail = |seen, used| {
            json!({"provider":"claude","credential":"work","accountDigest":"d-work",
            "window":"secondary","windowMinutes":WEEK_MINUTES,"resetsAt":iso(MON+7*DAY+125),
            "samples":[[seen,used]]})
        };
        let mut rows = hourly(&[(at - HOUR, Some("d-work"), 18.0), (at, Some("d-work"), 6.0)]);
        for r in &mut rows.rows {
            r.provider = "claude".into();
        }
        for seen in [at - HOUR, at] {
            let h = json!({"closed":[old],"trails":[trail(seen,50)]});
            let got = claude_weeks(&h, &[], &rows);
            assert_eq!(
                (got[0].open, got[0].ends_at, got[0].used, got[0].usd),
                (false, at, 60, 18.0)
            );
        }

        let h = json!({"closed":[old],"trails":[trail(at+HOUR,65)]});
        let got = claude_weeks(&h, &[], &rows);
        assert_eq!((got[0].open, got[0].used, got[0].usd), (true, 65, 24.0));

        let h = json!({"trails":[trail(at,60),trail(at+HOUR,65)]});
        let got = claude_weeks(&h, &[], &rows);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].open, got[0].used, got[0].usd), (true, 65, 24.0));

        let mut refill = trail(at + HOUR / 2, 5);
        refill["openedAt"] = json!(iso(at));
        let mut peer = trail(at + HOUR, 65);
        peer["plans"] = json!([{"at":at,"name":"Pro"},{"at":at+HOUR,"name":"Max"}]);
        let h = json!({"closed":[old],"trails":[peer,refill]});
        let got = claude_weeks(&h, &[], &rows);
        assert_eq!(got.len(), 2);
        assert_eq!(
            (got[1].open, got[1].ends_at, got[1].used, got[1].usd),
            (false, at, 60, 18.0)
        );
        assert_eq!((got[0].open, got[0].used, got[0].usd), (true, 5, 6.0));
        assert_eq!(got[1].plans.len(), 1);
        assert_eq!(got[1].plans[0].name, "Pro");
        assert_eq!(got[0].plans[0].name, "Max");
    }

    #[test]
    fn fleet_keeps_a_closed_reading_without_samples_when_trimming_a_peer() {
        let at = MON + DAY;
        let mut rows = hourly(&[(at - HOUR, Some("d-work"), 18.)]);
        rows.rows[0].provider = "claude".into();
        for skew in [-125, 125] {
            let history = json!({
                "closed":[{"provider":"claude","credential":"work","accountDigest":"d-work",
                    "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
                    "resetsAt":iso(MON+7*DAY),"seenAt":iso(at),"used":60,"samples":[]}],
                "trails":[{"provider":"claude","credential":"work","accountDigest":"d-work",
                    "window":"secondary","windowMinutes":WEEK_MINUTES,
                    "resetsAt":iso(MON+7*DAY+skew),"samples":[[at+HOUR,65]]},
                    {"provider":"claude","credential":"work","accountDigest":"d-work",
                    "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(at),
                    "resetsAt":iso(MON+7*DAY),"samples":[[at+HOUR/2,5]]}]
            });
            let got = claude_weeks(&history, &[], &rows);
            assert_eq!(got.len(), 2);
            assert_eq!(
                (got[1].used, got[1].usd, got[1].usd_per_percent),
                (60, 18., Some(0.3))
            );
            assert_eq!(got[0].used, 5);
        }
    }

    #[test]
    fn fleet_moves_a_plan_seen_between_the_refill_and_its_first_sample() {
        let at = MON + DAY;
        let history = json!({
            "closed":[{"provider":"claude","credential":"work","accountDigest":"d-work",
                "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
                "resetsAt":iso(MON+7*DAY),"seenAt":iso(at+1000),"used":52,
                "plans":[{"at":at,"name":"Pro"},{"at":at+1000,"name":"Max"}]}],
            "trails":[{"provider":"claude","credential":"work","accountDigest":"d-work",
                "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(at),
                "resetsAt":iso(MON+7*DAY),"samples":[[at+HOUR,5]]}]
        });
        let mut rows = hourly(&[(at - HOUR, Some("d-work"), 52.)]);
        rows.rows[0].provider = "claude".into();
        let got = claude_weeks(&history, &[], &rows);
        assert_eq!(got[1].usd_per_percent, Some(1.));
        assert_eq!(got[1].plans[0].name, "Pro");
        assert_eq!(got[0].plans[0].name, "Max");
        let later = reset_event(at + 2000, "weekly");
        let got = claude_weeks(&history, &[later], &rows);
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].plans.len(), 2);
        assert!(got[0].plans.is_empty());
    }

    #[test]
    fn fleet_readings_after_a_refill_do_not_replace_the_pre_reset_meter() {
        let at = MON + DAY;
        let seen = at - 120_000;
        let closed = |window, used, before| {
            json!({"provider":"claude","credential":"work",
            "window":window,"windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
            "resetsAt":iso(MON+7*DAY),"seenAt":iso(at+5*HOUR),"used":used,
            "samples":[[seen,before],[at+5*HOUR,used]]})
        };
        let trail = |window, start, end| {
            json!({"provider":"claude","credential":"work",
            "window":window,"windowMinutes":WEEK_MINUTES,"openedAt":iso(seen),
            "resetsAt":iso(MON+7*DAY),"samples":[[at+60_000,start],[at+HOUR,end]]})
        };
        let history = json!({"closed":[closed("secondary",91,52),closed(FABLE,2,96)],
            "trails":[trail("secondary",5,60),trail(FABLE,2,100)]});
        let mut refused = reset_event(at - 100_000, "fable");
        refused.ok = false;
        refused.message = "429 Too Many Requests".into();
        let mut legacy = reset_event(at, "fable");
        legacy.reset = None;
        let rows = hourly(&[]);
        assert_eq!(
            claude_weeks(&history, &[refused.clone()], &rows),
            claude_weeks(&history, &[], &rows)
        );
        let got = claude_weeks(&history, &[refused, legacy], &rows);
        assert_eq!(got.len(), 4);
        for w in got {
            if w.open {
                assert_eq!((w.opened_at, w.used), (at, if w.fable { 100 } else { 55 }));
            } else {
                assert_eq!((w.ends_at, w.used), (at, if w.fable { 96 } else { 52 }));
            }
        }
    }

    #[test]
    fn fleet_paired_drops_keep_the_weekly_remainder_without_a_local_log() {
        let at = MON + DAY;
        let old = |window, used| {
            json!({"provider":"claude","credential":"work",
            "window":window,"windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
            "resetsAt":iso(MON+7*DAY),"seenAt":iso(at),"used":used})
        };
        let new = |window, start, end| {
            json!({"provider":"claude","credential":"work",
            "window":window,"windowMinutes":WEEK_MINUTES,"openedAt":iso(at),
            "resetsAt":iso(MON+7*DAY),"samples":[[at+HOUR,start],[at+2*HOUR,end]]})
        };
        let mut history = json!({"closed":[old("secondary",60),old(FABLE,100)],
            "trails":[new("secondary",10,91),new(FABLE,0,2)]});
        let mut rows = hourly(&[(at, Some("d-work"), 4.0)]);
        rows.rows[0].provider = "claude".into();
        let weekly = |history: &Value, events: &[Event]| {
            claude_weeks(history, events, &rows)
                .into_iter()
                .find(|w| w.open && !w.fable)
                .unwrap()
        };
        let got = weekly(&history, &[]);
        assert_eq!(
            (got.used, got.baseline, got.excluded_usd),
            (81, Some(10), 4.0)
        );
        assert_eq!(weekly(&history, &[reset_event(at, "weekly")]).used, 91);
        history["trails"][1]["credential"] = json!("other");
        assert_eq!(weekly(&history, &[]).used, 91);
    }

    #[test]
    fn fleet_drop_and_confirmation_are_one_refill_despite_polling_skew() {
        let at = MON + DAY;
        let opened = at - 217_000;
        let history = json!({"closed":[{"provider":"claude","credential":"work",
            "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
            "resetsAt":iso(MON+7*DAY),"seenAt":iso(opened+12_495),"used":60}],
            "trails":[{"provider":"claude","credential":"work","window":"secondary",
            "windowMinutes":WEEK_MINUTES,"openedAt":iso(opened),"resetsAt":iso(MON+7*DAY),
            "samples":[[at-30,10],[at+20_000,10],[at+HOUR,91]]}]});
        let mut event = reset_event(at, "fable");
        event.reset.as_mut().unwrap().weekly = Some(60);
        let mut rows = hourly(&[
            (at - HOUR, Some("d-work"), 9.138),
            (at, Some("d-work"), 36.0),
        ]);
        for r in &mut rows.rows {
            r.provider = "claude".into();
        }
        let got = claude_weeks(&history, std::slice::from_ref(&event), &rows);
        assert_eq!(got.len(), 2);
        assert_eq!((got[1].ends_at, got[1].used, got[1].usd), (at, 60, 9.138));
        assert_eq!(
            (got[0].opened_at, got[0].used, got[0].baseline),
            (at, 81, Some(10))
        );
        assert!(close(got[0].usd + got[0].excluded_usd, 36.0));
        event.at += 60_000;
        assert_eq!(claude_weeks(&history, &[event], &rows).len(), 3);
    }

    #[test]
    fn a_confirmed_refill_reassigns_backfilled_plans_at_the_reset_time() {
        let at = MON + DAY;
        let seen = at - 120_000;
        let history = json!({
            "closed": [{"provider":"claude","credential":"work","accountDigest":"d-work",
                "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
                "resetsAt":iso(MON+7*DAY),"seenAt":iso(seen),"used":52}],
            "trails": [{"provider":"claude","credential":"work","accountDigest":"d-work",
                "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(seen),
                "resetsAt":iso(MON+7*DAY),"samples":[[at+60_000,0],[at+HOUR,10]],
                "plans":[{"at":at-1,"name":"Pro"},{"at":at,"name":"Max"}]}]
        });
        let mut rows = hourly(&[(at, Some("d-work"), 30.)]);
        rows.rows[0].provider = "claude".into();
        let got = claude_weeks(&history, &[reset_event(at, "weekly")], &rows);
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].usd_per_percent, Some(3.));
        assert_eq!(got[0].plans[0].name, "Max");
        assert_eq!(got[1].plans[0].name, "Pro");
        assert_eq!(got[1].ends_at, at);
    }

    #[test]
    fn a_refill_merges_overlapping_fleet_plans_in_timestamp_order() {
        let at = MON + DAY;
        let seen = at - 120_000;
        let history = json!({"closed": [
            {"provider":"claude","credential":"work","accountDigest":"d-work",
             "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
             "resetsAt":iso(MON+7*DAY),"seenAt":iso(seen),"used":52,
             "plans":[{"at":seen-100_000,"name":"Pro"},{"at":seen,"name":"Max"}]},
            {"provider":"claude","credential":"work","accountDigest":"d-work",
             "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(seen),
             "resetsAt":iso(MON+7*DAY),"seenAt":iso(at+60_000),"used":1,
             "plans":[{"at":seen-30_000,"name":"Pro"},{"at":at+60_000,"name":"Max"}]}
        ]});
        let got = claude_weeks(&history, &[reset_event(at, "weekly")], &hourly(&[]));
        let names = |week: &Week| {
            week.plans
                .iter()
                .map(|p| p.name.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&got[1]), ["Pro", "Max"]);
        assert_eq!(names(&got[0]), ["Max"]);
    }

    #[test]
    fn a_fable_refill_uses_the_log_time_and_counts_only_new_weekly_points() {
        let at = MON + DAY;
        let seen = at - 2 * 60_000;
        let first = at + 60_000;
        let closed = |window: &str, used| {
            json!({"provider":"claude", "credential":"work",
            "window":window, "windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
            "resetsAt":iso(MON+7*DAY),"seenAt":iso(seen),"used":used})
        };
        let trail = |window: &str, start, end| {
            json!({"provider":"claude","credential":"work",
            "window":window,"windowMinutes":WEEK_MINUTES,"openedAt":iso(seen),
            "resetsAt":iso(MON+7*DAY),"samples":[[first,start],[at+HOUR,end]]})
        };
        let history = json!({"closed":[closed("secondary",52),closed(FABLE,96)],
            "trails":[trail("secondary",5,8),trail(FABLE,2,7)]});
        let mut rows = hourly(&[
            (at - HOUR, Some("d-work"), 292.0),
            (at - HOUR, Some("d-work"), 52.0),
            (at, Some("d-work"), 60.0),
            (at, None, 8.0),
        ]);
        for (i, row) in rows.rows.iter_mut().enumerate() {
            row.provider = "claude".into();
            row.model = if i % 2 == 0 {
                "claude-fable-5-2"
            } else {
                "claude-opus-5-5"
            }
            .into();
        }
        let mut event = reset_event(at, "fable");
        for legacy in [false, true] {
            if legacy {
                event.reset = None;
            }
            let result = claude_weeks(&history, std::slice::from_ref(&event), &rows);
            assert_eq!(result.len(), 4);
            let get = |open, fable| {
                result
                    .iter()
                    .find(|w| w.open == open && w.fable == fable)
                    .unwrap()
            };
            let shut = get(false, false);
            assert_eq!((shut.ends_at, shut.used, shut.usd), (at, 52, 344.0));
            let fable = get(false, true);
            assert_eq!(
                (fable.ends_at, fable.used, fable.usd_per_percent),
                (at, 96, Some(292.0 / 96.0))
            );
            let new = get(true, true);
            assert_eq!(
                (new.opened_at, new.used, new.usd, new.unattributed_usd),
                (at, 7, 60.0, 0.0)
            );
            let weekly = get(true, false);
            assert_eq!(
                (weekly.opened_at, weekly.baseline, weekly.used),
                (at, Some(5), 3)
            );
            assert_eq!(
                (weekly.excluded_usd, weekly.usd, weekly.usd_per_percent),
                (1.0, 59.0, Some(59.0 / 3.0))
            );
        }
    }

    #[test]
    fn a_confirmed_reset_splits_even_before_polling_or_when_the_drop_was_missed() {
        let at = MON + DAY;
        let trail = |window: &str| {
            json!({"provider":"claude","credential":"work",
            "window":window,"windowMinutes":WEEK_MINUTES,"resetsAt":iso(MON+7*DAY),
            "samples":[[at-HOUR,1]]})
        };
        let mut history = json!({"trails":[trail("secondary"),trail("Fable only")]});
        history["trails"][0]["plans"] = json!([{"at":at-HOUR,"name":"Pro"}]);
        let rows = hourly(&[]);
        let mut e = reset_event(at, "fable");
        let got = claude_weeks(&history, &[e.clone()], &rows);
        assert_eq!(got.len(), 4);
        assert!(
            got.iter()
                .filter(|w| w.open)
                .all(|w| w.opened_at == at && w.used == 0 && w.usd_per_percent.is_none())
        );
        assert!(got.iter().any(|w| w.missing_baseline && !w.fable));
        assert!(got.iter().filter(|w| w.open).all(|w| w.plans.is_empty()));
        assert!(
            got.iter()
                .any(|w| !w.open && !w.fable && w.plans[0].name == "Pro")
        );
        assert!(
            got.iter()
                .filter(|w| !w.open)
                .all(|w| w.ends_at == at && w.used == if w.fable { 96 } else { 52 })
        );
        history["trails"][0]["samples"] =
            json!([[at - HOUR, 1], [at + HOUR, 2], [at + 2 * HOUR, 4]]);
        let got = claude_weeks(&history, &[reset_event(at, "weekly")], &rows);
        assert_eq!(got.len(), 3);
        assert!(got.iter().any(|w| w.open
            && !w.fable
            && w.opened_at == at
            && w.used == 4
            && w.baseline.is_none()));
        let first = reset_event(at, "weekly");
        let second = reset_event(at + 60_000, "weekly");
        let repeated = claude_weeks(&history, &[first.clone(), first, second], &rows);
        assert_eq!(repeated.iter().filter(|w| !w.fable).count(), 3);
        assert!(
            repeated
                .iter()
                .any(|w| w.opened_at == at && w.ends_at == at + 60_000)
        );
        e.ok = false;
        let mut other = reset_event(at, "full");
        other.reset.as_mut().unwrap().account = "different".into();
        let mut legacy = reset_event(at, "fable");
        legacy.reset = None;
        assert_eq!(
            claude_weeks(
                &history,
                &[e, other, legacy, reset_event(at, "session")],
                &rows
            ),
            claude_weeks(&history, &[], &rows)
        );
    }

    #[test]
    fn only_a_cleared_meter_starts_from_zero_and_a_missing_baseline_has_no_rate() {
        let at = MON + DAY;
        let window = |name: &str| {
            json!({"provider":"claude","credential":"work",
            "window":name,"windowMinutes":WEEK_MINUTES,"resetsAt":iso(MON+7*DAY),
            "samples":[[at-HOUR,1],[at+HOUR,2]]})
        };
        let history = json!({"trails":[window("secondary"),window(FABLE)]});
        let rows = hourly(&[]);
        let mut event = reset_event(at, "weekly");
        event.reset.as_mut().unwrap().clears = vec!["seven_day_overage_included".into()];
        let got = claude_weeks(&history, &[event], &rows);
        assert_eq!(got.len(), 3);
        assert!(
            got.iter()
                .any(|w| !w.fable && w.opened_at == MON && w.used == 2)
        );
        assert!(
            got.iter()
                .any(|w| w.fable && w.opened_at == at && w.used == 2)
        );

        let archived = |opened, seen, used| {
            json!({"provider":"claude","credential":"work",
            "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(opened),
            "resetsAt":iso(MON+7*DAY),"seenAt":iso(seen),"used":used})
        };
        let history = json!({"closed":[archived(MON,at-HOUR,52),archived(at-HOUR,at+HOUR,10)]});
        let got = claude_weeks(&history, &[reset_event(at, "fable")], &rows);
        assert_eq!(got.len(), 2);
        assert!(got[0].missing_baseline && got[0].usd_per_percent.is_none());
        assert_eq!(got[0].opened_at, at);
    }

    #[test]
    fn model_estimates_skip_the_reset_hour_but_both_meters_keep_its_spend() {
        let at = MON + HOUR + HOUR / 2;
        let trail = |window: &str, points: [u64; 4]| {
            json!({
                "provider": "claude", "credential": "work", "accountDigest": "d-work",
                "window": window, "windowMinutes": WEEK_MINUTES, "resetsAt": iso(MON + 7 * DAY),
                "samples": [[MON, points[0]], [MON + HOUR, points[1]],
                            [MON + 2 * HOUR, points[2]], [MON + 3 * HOUR, points[3]]]
            })
        };
        let history = json!({"trails": [
            trail("secondary", [50, 52, 5, 9]),
            trail(FABLE, [92, 96, 1, 4]),
        ]});
        let mut rows = hourly(&[
            (MON, Some("d-work"), 10.0),
            (MON + HOUR, Some("d-work"), 60.0),
            (MON + 2 * HOUR, Some("d-work"), 20.0),
        ]);
        for row in &mut rows.rows {
            row.provider = "claude".into();
            row.model = "claude-fable-5-2".into();
        }
        let got = claude_weeks(&history, &[reset_event(at, "fable")], &rows);
        assert_eq!(got.len(), 4);
        for w in got {
            if w.fable {
                assert!(w.intervals.is_empty());
                assert_eq!(w.usd, if w.open { 50.0 } else { 40.0 });
            } else {
                assert_eq!(w.intervals.len(), 1);
                let i = &w.intervals[0];
                if w.open {
                    assert_eq!((w.used, w.usd, w.excluded_usd), (4, 20.0, 30.0));
                    assert_eq!(w.meter.zip(w.baseline).map(|(m, b)| m - b), Some(4));
                    assert_eq!(
                        (i.from, i.used, i.usd["claude-fable-5-2"]),
                        (MON + 2 * HOUR, 4, 20.0)
                    );
                } else {
                    assert_eq!(w.usd, 40.0);
                    assert_eq!(
                        (i.until, i.used, i.usd["claude-fable-5-2"]),
                        (MON + HOUR, 2, 10.0)
                    );
                }
            }
        }
    }

    #[test]
    fn archived_readings_belong_only_to_their_reset_period() {
        let at = MON + DAY;
        let archived = |seen, used| {
            json!({"provider":"claude","credential":"work","accountDigest":"d-work",
            "window":"secondary","windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
            "resetsAt":iso(MON+7*DAY),"seenAt":iso(seen),"used":used})
        };
        let mut rows = hourly(&[
            (at - HOUR, Some("d-work"), 104.0),
            (at, Some("d-work"), 196.0),
        ]);
        for r in &mut rows.rows {
            r.provider = "claude".into();
        }
        let reset = |time| {
            let mut e = reset_event(time, "fable");
            e.reset.as_mut().unwrap().weekly = None;
            e
        };
        let prior = archived(at - HOUR, 52);
        let later = archived(at + 2 * HOUR, 60);
        for records in [json!([prior, later]), json!([later, prior])] {
            let history = json!({"closed":records});
            let got = claude_weeks(&history, &[reset(at)], &rows);
            assert_eq!(got.len(), 2);
            assert_eq!((got[1].used, got[1].usd_per_percent), (52, Some(2.)));
            assert!(got[0].missing_baseline);
            assert_eq!(got[0].usd, 196.);
            let twice = claude_weeks(
                &history,
                &[reset_event(at, "weekly"), reset(at + HOUR)],
                &rows,
            );
            assert_eq!(twice.len(), 3);
            assert_eq!(twice[1].used, 0);
            assert_eq!(twice[1].usd, 196.);
        }
        let history = json!({"closed":[prior, archived(at, 10), later]});
        let got = claude_weeks(
            &history,
            &[reset_event(at, "weekly"), reset(at + HOUR)],
            &rows,
        );
        assert_eq!((got[2].used, got[1].used), (52, 10));
    }

    #[test]
    fn a_missed_reset_still_splits_spend_when_the_samples_expire() {
        let at = MON + DAY;
        let archived = |window: &str, used| {
            json!({"provider":"claude","credential":"work","accountDigest":"d-work",
            "window":window,"windowMinutes":WEEK_MINUTES,"openedAt":iso(MON),
            "resetsAt":iso(MON+7*DAY),"seenAt":iso(at+HOUR),"used":used})
        };
        let history = json!({"closed":[archived("secondary",60),archived(FABLE,98)]});
        let mut rows = hourly(&[
            (at - HOUR, Some("d-work"), 104.0),
            (at, Some("d-work"), 196.0),
        ]);
        for r in &mut rows.rows {
            r.provider = "claude".into();
            r.model = "claude-fable-5-2".into();
        }
        let got = claude_weeks(&history, &[reset_event(at, "fable")], &rows);
        let duplicate = json!({"closed":[archived("secondary",60),archived("secondary",60),archived(FABLE,98)]});
        let merged = claude_weeks(&duplicate, &[reset_event(at, "fable")], &rows);
        assert_eq!(merged, got);
        assert_eq!(got.len(), 4);
        let weekly = got.iter().find(|w| !w.fable && w.opened_at == at).unwrap();
        assert!(weekly.missing_baseline && weekly.usd_per_percent.is_none());
        assert_eq!(weekly.usd, 196.0);
        assert!(got.iter().any(|w| !w.fable
            && w.ends_at == at
            && w.used == 52
            && w.usd_per_percent == Some(2.0)));
        assert!(got.iter().any(|w| w.fable
            && w.opened_at == at
            && w.used == 98
            && w.usd_per_percent == Some(2.0)));
    }

    #[test]
    fn a_zero_weekly_reading_counts_the_whole_period_after_the_reset() {
        let at = MON + DAY;
        let history = json!({"trails":[{"provider":"claude","credential":"work",
            "window":"secondary","windowMinutes":WEEK_MINUTES,"resetsAt":iso(MON+7*DAY),
            "samples":[[at-HOUR,52],[at+HOUR/2,0],[at+HOUR,4]]}]});
        let mut rows = hourly(&[(at, Some("d-work"), 16.0)]);
        rows.rows[0].provider = "claude".into();
        let got = claude_weeks(&history, &[reset_event(at, "fable")], &rows);
        assert_eq!(got[0].baseline, Some(0));
        assert_eq!(
            (got[0].excluded_usd, got[0].usd_per_percent),
            (0.0, Some(4.0))
        );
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
            &[],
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
            &[],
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
        known.insert("d-gone".into(), "d-gone".into());
        let weeks = weeks(
            &history,
            &[],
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
        let weeks = weeks(
            &history,
            &[],
            &rows,
            &digests(),
            &known(),
            &TimeZone::UTC,
            now,
        );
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
            &[],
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
            &[],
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
                &[],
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
    fn both_parts_of_an_expired_trail_lack_a_final_reading() {
        let at = OFFERS[0].from;
        let mut week = closed("work", "secondary", WEEK_MINUTES, at - DAY, 26);
        week["provider"] = json!("claude");
        week["accountDigest"] = json!("d-work");
        week["samples"] = json!([[at - 2 * HOUR, 20], [at - HOUR, 24], [at + HOUR, 26]]);
        let history = History {
            data: json!({"trails":[week]}),
            written_at: Some(at + HOUR),
        };
        let mut rows = hourly(&[(at - HOUR, Some("d-work"), 24.), (at, Some("d-work"), 12.)]);
        for r in &mut rows.rows {
            r.provider = "claude".into();
        }
        let got = super::weeks(
            &history,
            &[],
            &rows,
            &HashMap::new(),
            &known(),
            &TimeZone::UTC,
            at + 7 * DAY,
        );
        assert_eq!(got.len(), 2);
        assert_eq!((got[1].usd, got[0].usd), (24., 12.));
        for w in got {
            assert_eq!(w.usd_per_percent, None);
            assert!(!w.open && w.missing_final && w.intervals.is_empty());
        }
    }

    #[test]
    fn an_expired_trail_is_not_a_completed_measurement() {
        let due = MON + 7 * DAY;
        let mut week = closed("work", "secondary", WEEK_MINUTES, MON, 60);
        week["provider"] = json!("claude");
        week["accountDigest"] = json!("d-work");
        week["samples"] = json!([[MON + DAY, 60]]);
        let mut rows = hourly(&[(MON + 2 * DAY, Some("d-work"), 120.)]);
        rows.rows[0].provider = "claude".into();
        let read = |key: &str, written, now| {
            let history = History {
                data: json!({key:[week]}),
                written_at: Some(written),
            };
            let got = super::weeks(
                &history,
                &[],
                &rows,
                &HashMap::new(),
                &known(),
                &TimeZone::UTC,
                now,
            );
            assert_eq!(got.len(), 1);
            serde_json::to_value(&got[0]).unwrap()
        };
        let open = read("trails", due - DAY, due - 1);
        assert_eq!(open["usdPerPercent"], 2.);
        assert!(open["missingFinal"].is_null());
        for now in [due, due + DAY] {
            let expired = read("trails", due - DAY, now);
            assert_eq!(expired["open"], false);
            assert_eq!(expired["used"], 60);
            assert_eq!(expired["usd"], 120.);
            assert!(expired["usdPerPercent"].is_null());
            assert_eq!(expired["missingFinal"], true);
        }
        let closed = read("closed", due, due + DAY);
        assert_eq!(closed["usdPerPercent"], 2.);
        assert!(closed["missingFinal"].is_null());
    }

    #[test]
    fn a_closed_week_keeps_its_spend_when_the_deadline_passes() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = dir.path().join("tokengauge-usage.json");
        let path = history_paths(&snapshot)[0].clone();
        let at = MON + DAY;
        let due = MON + 7 * DAY;
        let mut week = closed("work", "secondary", WEEK_MINUTES, MON, 60);
        week["provider"] = json!("claude");
        week["accountDigest"] = json!("d-work");
        let mut rows = hourly(&[(at - HOUR, Some("d-work"), 18.0), (at, Some("d-work"), 6.0)]);
        for r in &mut rows.rows {
            r.provider = "claude".into();
        }
        let write = |written, trails: Value| {
            std::fs::write(&path, json!({"closed":[week],"trails":trails}).to_string()).unwrap();
            let time = std::time::UNIX_EPOCH + std::time::Duration::from_millis(written as u64);
            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(time)
                .unwrap();
        };
        let read = |now| {
            let got = super::weeks(
                &history(&snapshot).unwrap(),
                &[],
                &rows,
                &HashMap::new(),
                &known(),
                &TimeZone::UTC,
                now,
            );
            assert_eq!(got.len(), 1);
            let w = &got[0];
            (w.open, w.ends_at, w.used, w.usd)
        };
        let stale = json!({"provider":"claude","credential":"work","accountDigest":"d-work",
            "window":"secondary","windowMinutes":WEEK_MINUTES,"resetsAt":iso(due),
            "samples":[[at-HOUR,50]]});
        for trails in [json!([]), json!([stale])] {
            write(at + HOUR, trails);
            for now in [due - 1, due, due + DAY] {
                assert_eq!(read(now), (false, at, 60, 18.0));
            }
        }
        let current = json!({"provider":"claude","credential":"work","accountDigest":"d-work",
            "window":"secondary","windowMinutes":WEEK_MINUTES,"resetsAt":iso(due),
            "samples":[[at+HOUR,65]]});
        write(at + 2 * HOUR, json!([current]));
        assert_eq!(read(due - 1), (true, due - 1, 65, 24.0));
        assert_eq!(read(due + DAY), (false, due, 65, 24.0));
        write(due, json!([]));
        assert_eq!(read(due + DAY), (false, due, 60, 24.0));
    }

    #[test]
    fn the_fleets_view_is_read_first_and_this_machines_history_without_it() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = dir.path().join("tokengauge-usage.json");
        let own = dir.path().join("tokengauge-window-history.json");
        let fleet = dir.path().join("tokengauge-window-fleet.json");
        std::fs::write(&own, r#"{"from": "own"}"#).unwrap();
        std::fs::write(&fleet, r#"{"from": "fleet"}"#).unwrap();
        assert_eq!(history(&snapshot).unwrap().data["from"], "fleet");
        std::fs::remove_file(&fleet).unwrap();
        assert_eq!(history(&snapshot).unwrap().data["from"], "own");
    }

    #[test]
    fn a_history_that_cannot_be_read_is_an_error_and_a_missing_one_is_none() {
        let dir = tempfile::tempdir().unwrap();
        let snapshot = dir.path().join("tokengauge-usage.json");
        assert_eq!(history(&snapshot).unwrap().data, Value::Null);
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
            &[],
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
