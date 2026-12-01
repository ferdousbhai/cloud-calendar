//! `cloud-calendar watch`: one JSON object a line for each timed event as it reaches one of the
//! lead times of `notify_minutes`, for a program that wants to know what is coming up as it comes
//! up (an agent's inbox) rather than ask. It is the same moment `notify` shows a notification, said
//! to a pipe instead of to the desktop, and it needs no timer: it stays running.
//!
//! It keeps a cache of its own of the next day's events, read again every `notify::REFRESH`, and
//! writes nothing: the notifier's cache and what it has sent are the notifier's alone. All-day
//! events are not said, as they are not notified.

use chrono::{DateTime, Utc};
use serde::Serialize;
use std::time::Duration;

use crate::notify::{self, Upcoming};
use crate::types::{Event, Range};
use crate::unified::Calendars;

const LOOKAHEAD: chrono::Duration = chrono::Duration::hours(24);
/// As far back as `--since` reaches: nothing older is still coming up.
const REACH: chrono::Duration = chrono::Duration::hours(24);

/// One line: an event that starts in `minutes_before` minutes. `source`, `id`, `at`, `from` and
/// `text` are the fields every app's `watch` gives (`at` in Unix milliseconds); the rest is the
/// calendar's own.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Line {
    pub source: &'static str,
    /// The event, its start and the lead: one line is one id, so a reader can drop a repeat.
    pub id: String,
    /// When the lead was reached.
    pub at: i64,
    /// The calendar the event is in.
    pub from: String,
    pub title: String,
    /// The title and the notification's own body: "Dentist · in 10 min · 14:00–15:00 · Main St · Work".
    pub text: String,
    pub event: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    pub minutes_before: u32,
}

/// The lines for every lead reached after `after` and no later than `until`, oldest first. `until`
/// is the next look: a lead that will be reached before it is said now, a little early, since by
/// the next look the event may have started and would no longer be said at all (with a look every
/// 15 minutes and a lead of 10, that was one event in three). An event that has started at `now`
/// is not said, however late the reader is: it is no longer coming up.
pub fn lines(
    upcoming: &[Upcoming],
    leads: &[u32],
    after: DateTime<Utc>,
    now: DateTime<Utc>,
    until: DateTime<Utc>,
) -> Vec<Line> {
    let mut out = Vec::new();
    for e in upcoming.iter().filter(|e| e.start > now) {
        for minutes in leads {
            let reached = e.start - chrono::Duration::minutes(i64::from(*minutes));
            if reached > after && reached <= until {
                out.push(Line {
                    source: "calendar",
                    id: format!("{}|{}|{minutes}", e.id, e.start.timestamp()),
                    at: reached.timestamp_millis(),
                    from: e.calendar.clone(),
                    title: e.title.clone(),
                    text: format!("{} · {}", e.title, notify::body(e, now)),
                    event: e.id.clone(),
                    start: e.start,
                    end: e.end,
                    location: e.location.clone(),
                    minutes_before: *minutes,
                });
            }
        }
    }
    out.sort_by(|a, b| (a.at, &a.id).cmp(&(b.at, &b.id)));
    out
}

/// Follow the calendars until `say` returns false (its reader is gone) or `max_polls` looks have
/// been taken: every `interval`, say each lead reached since the last look. The first look starts
/// from `since`, no further back than a day, or from now.
pub fn follow(
    calendars: &Calendars,
    leads: &[u32],
    since: Option<DateTime<Utc>>,
    interval: Duration,
    max_polls: Option<u64>,
    mut say: impl FnMut(&Line) -> bool,
) {
    let mut cached: Vec<Upcoming> = Vec::new();
    let mut fetched_at: Option<DateTime<Utc>> = None;
    let started = Utc::now();
    let mut after = since.map_or(started, |since| since.clamp(started - REACH, started));
    let mut polls = 0u64;
    loop {
        let now = Utc::now();
        if fetched_at.is_none_or(|t| now - t >= notify::REFRESH || t > now) {
            let soon = Range {
                start: now - chrono::Duration::minutes(1),
                end: now + LOOKAHEAD,
            };
            let listing = calendars.events(&soon);
            let failed: Vec<String> = listing.warnings.iter().map(|w| w.account.clone()).collect();
            let next_day: Vec<Event> = listing.items;
            cached = notify::merge_refresh(std::mem::take(&mut cached), notify::upcoming(&next_day), &failed);
            // A read some account did not answer is not fresh: the next look asks again.
            fetched_at = failed.is_empty().then_some(now);
        }
        // Up to the next look, so that no lead falls between two looks and is lost.
        let until = now + chrono::Duration::from_std(interval).unwrap_or_else(|_| chrono::Duration::zero());
        for line in lines(&cached, leads, after, now, until) {
            if !say(&line) {
                return;
            }
        }
        after = until;
        cached.retain(|u| u.start > now);
        polls += 1;
        if max_polls.is_some_and(|max| polls >= max) {
            return;
        }
        std::thread::sleep(interval);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn ev(id: &str, h: u32, m: u32) -> Upcoming {
        let start = Utc.with_ymd_and_hms(2026, 10, 9, h, m, 0).unwrap();
        Upcoming {
            id: id.into(),
            title: "Dentist".into(),
            start,
            end: start + chrono::Duration::hours(1),
            location: Some("Main St".into()),
            calendar: "Work".into(),
        }
    }

    fn at(h: u32, m: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 10, 9, h, m, 0).unwrap()
    }

    #[test]
    fn a_lead_is_said_once_as_it_is_reached() {
        let list = vec![ev("hey:a", 14, 0), ev("hey:b", 15, 0)];
        // Not yet reached.
        assert!(lines(&list, &[10], at(13, 48), at(13, 49), at(13, 49)).is_empty());
        let said = lines(&list, &[10], at(13, 49), at(13, 50), at(13, 50));
        assert_eq!(said.len(), 1);
        let line = &said[0];
        assert_eq!(
            (
                line.source,
                line.id.as_str(),
                line.at,
                line.from.as_str(),
                line.minutes_before
            ),
            (
                "calendar",
                format!("hey:a|{}|10", at(14, 0).timestamp()).as_str(),
                at(13, 50).timestamp_millis(),
                "Work",
                10
            )
        );
        assert!(
            line.text.starts_with("Dentist · in 10 min · ") && line.text.ends_with(" · Main St · Work"),
            "{}",
            line.text
        );
        // The next look starts after this one: nothing twice.
        assert!(lines(&list, &[10], at(13, 50), at(13, 51), at(13, 51)).is_empty());
    }

    #[test]
    fn a_late_reader_is_told_what_is_still_coming_up_and_nothing_that_started() {
        let list = vec![ev("hey:a", 14, 0), ev("hey:b", 15, 0)];
        // Away since 13:00, back at 14:52: a's leads were reached and a has started; b's 30 was reached, its 5 not yet.
        let said = lines(&list, &[30, 5], at(13, 0), at(14, 52), at(14, 52));
        let which: Vec<(&str, u32)> = said.iter().map(|l| (l.event.as_str(), l.minutes_before)).collect();
        assert_eq!(which, vec![("hey:b", 30)]);
        // Two leads reached in one look: both said, in the order they were reached.
        let both = lines(&list, &[30, 5], at(13, 0), at(13, 56), at(13, 56));
        let which: Vec<u32> = both.iter().map(|l| l.minutes_before).collect();
        assert_eq!(which, vec![30, 5]);
    }

    #[test]
    fn a_lead_that_falls_before_the_next_look_is_said_now_so_that_no_interval_loses_one() {
        let list = vec![ev("hey:a", 14, 0)];
        // A look every 15 minutes, a lead of 10: at 13:45 the lead (13:50) is before the next look (14:00), by
        // which the event will have started. It is said at 13:45, and not again.
        let said = lines(&list, &[10], at(13, 30), at(13, 45), at(14, 0));
        assert_eq!(said.len(), 1);
        assert_eq!(said[0].at, at(13, 50).timestamp_millis());
        assert!(said[0].text.starts_with("Dentist · in 15 min · "), "{}", said[0].text);
        assert!(lines(&list, &[10], at(14, 0), at(14, 0), at(14, 15)).is_empty());
        // A lead past the next look waits for it.
        assert!(lines(&list, &[10], at(13, 15), at(13, 30), at(13, 45)).is_empty());
    }

    #[test]
    fn a_line_is_one_json_object_with_the_fields_every_watch_gives() {
        let line = &lines(&[ev("hey:a", 14, 0)], &[10], at(13, 49), at(13, 50), at(13, 50))[0];
        let v = serde_json::to_value(line).unwrap();
        for field in [
            "source",
            "id",
            "at",
            "from",
            "text",
            "title",
            "start",
            "end",
            "minutes_before",
        ] {
            assert!(!v[field].is_null(), "{field} in {v}");
        }
        assert_eq!(v["start"], "2026-10-09T14:00:00Z");
        assert!(!serde_json::to_string(line).unwrap().contains('\n'));
    }
}
