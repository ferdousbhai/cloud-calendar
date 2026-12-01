//! The day's events for Omarchy's bar. `cloud-calendar notify`, which the timer runs every minute, writes
//! `$XDG_RUNTIME_DIR/cloud-calendar/bar.json` with each run, and the Cloud Calendar bar widget (`plugin/`) only reads
//! it: the widget asks no account anything and starts nothing to know the time of the next event.
//!
//! ```json
//! {"at":1796126400,"accounts":2,"failed":0,
//!  "events":[{"title":"Dentist","start":1796135400,"end":1796139000,"all_day":false}]}
//! ```
//!
//! `at`, `start` and `end` are unix seconds; an all-day event runs from the local midnight of its first day to
//! that of the day after its last. `accounts` is how many are linked, `failed` how many did not answer the last
//! read. The events are those of today and the six days after, in start order, at most `MAX_EVENTS`, each title
//! on one line of at most `MAX_TITLE` characters. A title is all the file says of an event: no notes, no place,
//! no people, no calendar's name.
//!
//! The widget is installed apart from the package and may be older or newer than the command writing: fields
//! are only ever added, never renamed or removed. It takes a file whose `at` is minutes old for a timer that
//! is not running.

use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

use crate::config;
use crate::types::{Event, Range, local_midnight};

/// Days read for the bar, today first: enough to find the next day with something on it.
pub const DAYS: u32 = 7;
pub const MAX_EVENTS: usize = 40;
pub const MAX_TITLE: usize = 80;

/// One event as the notifier keeps it between two reads of the accounts. `id` says whose it is when an account
/// does not answer, and is not written to the bar's file.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Kept {
    pub id: String,
    pub title: String,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
}

/// The window the bar's events are read in: local today and the days after it.
pub fn window(now: DateTime<Utc>) -> Option<Range> {
    Range::days(now.with_timezone(&Local).date_naive(), DAYS).ok()
}

/// A title on one line, cut to `MAX_TITLE` characters.
pub fn title(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > MAX_TITLE {
        let cut: String = line.chars().take(MAX_TITLE - 1).collect();
        format!("{cut}…")
    } else {
        line
    }
}

pub fn kept(events: &[Event]) -> Vec<Kept> {
    events
        .iter()
        .map(|e| Kept {
            id: e.id.clone(),
            title: title(&e.title),
            start: e.start.instant().timestamp(),
            end: e.end.instant().timestamp(),
            all_day: e.all_day,
        })
        .collect()
}

/// The refreshed list: `fresh` for every account that answered, and what was kept of the accounts in `failed`,
/// in start order with all-day events first on their day.
pub fn merge(previous: Vec<Kept>, fresh: Vec<Kept>, failed: &[String]) -> Vec<Kept> {
    let owned_by_failed = |k: &Kept| failed.iter().any(|a| k.id.starts_with(&format!("{a}:")));
    let mut out: Vec<Kept> = previous.into_iter().filter(owned_by_failed).collect();
    out.extend(fresh.into_iter().filter(|k| !owned_by_failed(k)));
    out.sort_by_key(|k| (k.start, !k.all_day));
    out
}

/// The file's contents at `now`: what is kept and not over before today, the first `MAX_EVENTS`.
pub fn line(events: &[Kept], accounts: usize, failed: usize, now: DateTime<Utc>) -> serde_json::Value {
    let today = local_midnight(now.with_timezone(&Local).date_naive()).timestamp();
    let events: Vec<serde_json::Value> = events
        .iter()
        .filter(|k| k.end > today || k.start >= today)
        .take(MAX_EVENTS)
        .map(|k| serde_json::json!({ "title": k.title, "start": k.start, "end": k.end, "all_day": k.all_day }))
        .collect();
    serde_json::json!({ "at": now.timestamp(), "accounts": accounts, "failed": failed, "events": events })
}

/// Where the file goes; `None` without a session runtime directory.
pub fn path() -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())?;
    Some(PathBuf::from(dir).join("cloud-calendar").join("bar.json"))
}

/// Writes the file, replacing it in one step, for you alone to read. A bar that cannot be told is no failure of
/// the notifier's.
pub fn write(events: &[Kept], accounts: usize, failed: usize, now: DateTime<Utc>) {
    if let Some(path) = path()
        && let Ok(bytes) = serde_json::to_vec(&line(events, accounts, failed, now))
    {
        let _ = config::write_private(&path, &bytes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(id: &str, start: i64, all_day: bool) -> Kept {
        Kept {
            id: id.into(),
            title: id.into(),
            start,
            end: start + 3600,
            all_day,
        }
    }

    #[test]
    fn a_title_is_one_short_line_and_never_more_than_text() {
        assert_eq!(title("  Lunch\n\twith   Sam \r\n"), "Lunch with Sam");
        let long = title(&"é".repeat(300));
        assert_eq!(long.chars().count(), MAX_TITLE);
        assert!(long.ends_with('…'));
        // Markup is the widget's to show as text; nothing here reads or changes it.
        assert_eq!(title("<img src=x> <b>Bold</b>"), "<img src=x> <b>Bold</b>");
    }

    #[test]
    fn the_file_holds_a_bounded_list_and_nothing_but_titles_and_times() {
        let now = Utc::now();
        let today = local_midnight(now.with_timezone(&Local).date_naive()).timestamp();
        let mut events = vec![k("icloud:yesterday", today - 7200, false)];
        events.extend((0..100).map(|i| k(&format!("icloud:{i}"), today + i * 60, false)));
        let v = line(&events, 2, 1, now);
        assert_eq!(
            (v["at"].as_i64(), v["accounts"].as_u64(), v["failed"].as_u64()),
            (Some(now.timestamp()), Some(2), Some(1))
        );
        let list = v["events"].as_array().unwrap();
        assert_eq!(list.len(), MAX_EVENTS);
        assert_eq!(list[0]["title"], "icloud:0", "what ended before today is left out");
        let mut keys: Vec<&str> = list[0].as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["all_day", "end", "start", "title"]);
    }

    #[test]
    fn an_account_that_did_not_answer_keeps_its_events() {
        let previous = vec![k("icloud:a", 300, false), k("hey:old", 100, false)];
        let fresh = vec![k("hey:new", 200, false), k("hey:day", 200, true)];
        let ids: Vec<String> = merge(previous, fresh, &["icloud".into()])
            .into_iter()
            .map(|k| k.id)
            .collect();
        assert_eq!(ids, ["hey:day", "hey:new", "icloud:a"]);
    }
}
