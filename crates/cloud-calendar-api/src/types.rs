//! Calendars and events as every provider hands them out.
//!
//! Times: a timed event starts and ends at instants (`Time::At`, UTC inside, shown in local time);
//! an all-day event spans dates (`Time::Date`) with an exclusive end, as iCalendar has it: a
//! one-day event on the 9th runs from the 9th to the 10th.

use chrono::{DateTime, Local, NaiveDate, TimeZone, Utc};
use serde::{Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Time {
    At(DateTime<Utc>),
    Date(NaiveDate),
}

impl Time {
    /// The instant it stands for: a date is its local midnight.
    pub fn instant(&self) -> DateTime<Utc> {
        match self {
            Time::At(t) => *t,
            Time::Date(d) => local_midnight(*d),
        }
    }

    /// The local calendar date it falls on.
    pub fn local_date(&self) -> NaiveDate {
        match self {
            Time::At(t) => t.with_timezone(&Local).date_naive(),
            Time::Date(d) => *d,
        }
    }

    pub fn is_date(&self) -> bool {
        matches!(self, Time::Date(_))
    }
}

/// A date's first instant in the local time zone (the earliest one, across a DST change).
pub fn local_midnight(d: NaiveDate) -> DateTime<Utc> {
    let naive = d.and_hms_opt(0, 0, 0).unwrap_or_default();
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|t| t.with_timezone(&Utc))
        .unwrap_or_else(|| naive.and_utc())
}

impl std::fmt::Display for Time {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Time::At(t) => f.write_str(
                &t.with_timezone(&Local)
                    .to_rfc3339_opts(chrono::SecondsFormat::Secs, false),
            ),
            Time::Date(d) => write!(f, "{}", d.format("%Y-%m-%d")),
        }
    }
}

impl Serialize for Time {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

/// A window of time to read events in, `[start, end)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Range {
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

impl Range {
    /// Local days `from` through `from + days - 1`, or an error past the dates a calendar holds.
    pub fn days(from: NaiveDate, days: u32) -> crate::Result<Self> {
        let to = from
            .checked_add_days(chrono::Days::new(u64::from(days.max(1))))
            .ok_or_else(|| crate::Error::bad_request(format!("{days} days from {from} is out of range")))?;
        Ok(Self {
            start: local_midnight(from),
            end: local_midnight(to),
        })
    }

    /// One local day, for sorting events into the days of a window already read. It can't fail:
    /// at the last date chrono holds, the day ends there.
    pub fn day(d: NaiveDate) -> Self {
        let next = d.checked_add_days(chrono::Days::new(1)).unwrap_or(NaiveDate::MAX);
        Self {
            start: local_midnight(d),
            end: local_midnight(next),
        }
    }

    /// Whether an event from `start` to `end` overlaps the window.
    pub fn overlaps(&self, start: &Time, end: &Time) -> bool {
        let (s, e) = (start.instant(), end.instant());
        s < self.end && (e > self.start || (e == s && s >= self.start))
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Calendar {
    /// `<account>:<provider's own id>`.
    pub id: String,
    pub account: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// You can add events to it.
    pub writable: bool,
    /// Its account's own calendar app has it switched off, so its events are not read here (Google's `selected`).
    #[serde(skip)]
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Event {
    /// `<account>:<provider's own id>`; an occurrence of a repeating event ends in `~<the day it starts>`.
    pub id: String,
    pub account: String,
    pub calendar_id: String,
    pub calendar: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    pub title: String,
    pub start: Time,
    pub end: Time,
    pub all_day: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// One occurrence of a repeating event: edits and deletes reach the whole series.
    pub recurring: bool,
}

impl Event {
    /// Start order, all-day events first on their day.
    pub fn sort_key(&self) -> (chrono::DateTime<Utc>, bool, String) {
        (self.start.instant(), !self.all_day, self.title.to_lowercase())
    }

    /// Whether each of `words` is somewhere in the title, the location or the notes, whatever the case of either.
    /// No words match every event.
    pub fn has_words<S: AsRef<str>>(&self, words: &[S]) -> bool {
        let text = [Some(&self.title), self.location.as_ref(), self.notes.as_ref()]
            .into_iter()
            .flatten()
            .map(|part| part.to_lowercase())
            .collect::<Vec<_>>()
            .join("\n");
        words.iter().all(|word| text.contains(&word.as_ref().to_lowercase()))
    }
}

/// Someone an event was sent to, and what they answered.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Attendee {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
    /// `accepted`, `declined`, `tentative` or `pending` (no answer yet); else the provider's own word, lower-case.
    pub answer: String,
    /// The one who sent the invitation.
    pub organizer: bool,
}

/// An answer to an invitation in the words every provider's are mapped to (see `Attendee::answer`).
pub fn answer(raw: &str) -> String {
    let word = raw.trim().to_lowercase().replace(['-', '_'], "");
    match word.as_str() {
        "" | "needsaction" | "pending" | "invited" | "unanswered" | "unknown" => "pending".into(),
        "maybe" | "tentative" => "tentative".into(),
        "yes" | "accepted" => "accepted".into(),
        "no" | "declined" => "declined".into(),
        _ => raw.trim().to_lowercase(),
    }
}

/// A reminder set on an event.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Alarm {
    /// Minutes before the event starts (negative: after it has).
    pub minutes_before: i64,
    /// How it reaches you, or the provider's own words for it, where it says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub how: Option<String>,
}

/// One event in full: what a listing says of it, and what only a read of the event itself does.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EventDetail {
    #[serde(flatten)]
    pub event: Event,
    /// How it repeats: an iCalendar rule (`FREQ=WEEKLY;BYDAY=MO`) from Google, and iCloud's and HEY's own words
    /// for it (`Repeats every 2 weeks`, `every year`). None for an event that doesn't repeat, and for a repeating
    /// one whose rule wasn't given.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repeat: Option<String>,
    pub attendees: Vec<Attendee>,
    pub alarms: Vec<Alarm>,
    /// The address kept on the event (iCloud's URL field), else the event's own page at its provider.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// Where its video call is joined, where the provider says.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meeting_link: Option<String>,
}

/// A new event. Dates for both ends make it all-day.
#[derive(Debug, Clone, PartialEq)]
pub struct NewEvent {
    pub calendar_id: String,
    pub title: String,
    pub start: Time,
    pub end: Time,
    pub location: Option<String>,
    pub notes: Option<String>,
}

/// A change to an event: only what is `Some` changes; an empty location or notes clears it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventChange {
    pub title: Option<String>,
    pub start: Option<Time>,
    pub end: Option<Time>,
    pub location: Option<String>,
    pub notes: Option<String>,
}

impl EventChange {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    pub fn moves(&self) -> bool {
        self.start.is_some() || self.end.is_some()
    }
}

/// Checks an event's ends: both dates or both instants, and the end after the start.
pub fn check_span(start: &Time, end: &Time) -> crate::Result<()> {
    if start.is_date() != end.is_date() {
        return Err(crate::Error::bad_request(
            "an event's start and end must both be dates (all-day) or both be times",
        ));
    }
    if end <= start {
        return Err(crate::Error::bad_request(format!(
            "the end ({end}) must come after the start ({start})"
        )));
    }
    Ok(())
}
