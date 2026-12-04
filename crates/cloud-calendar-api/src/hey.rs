//! HEY Calendar through the official `hey` CLI (basecamp/hey-cli 1.7): every call is
//! `hey … --json`, mapped into cloud-calendar's types. The CLI owns the login (`hey auth login`,
//! one browser OAuth); cloud-calendar never sees a token.
//!
//! Commands used: `hey calendar list`, `hey event week <date> --all` (HEY's own expansion of
//! repeating events, over the calendars switched on in HEY), `hey event add`, `hey event edit` and
//! `hey event delete`. hey has no read of one event and no search of events: one event in full is its row of the
//! week its ID names, and a search reads every week of its window (`hey event list` reads a window at once, but
//! lists a repeating event only on the day its series began). Clock times are written in this machine's IANA time zone and named with
//! `--time-zone`: hey 1.7 otherwise sends an empty zone when `TZ` is unset (usual on Arch), which
//! HEY reads as UTC. A repeating event can't be changed here: `hey event edit <series>` finds a
//! series by the day it began (or within a year of today), which a week listing doesn't give.
//! JSON shapes: hey-sdk's `generated.Recording` and `generated.Calendar` (basecamp/hey-sdk Go
//! client), which `hey … --json` prints.
//!
//! hey keeps its sign-in in the keyring unless no keyring is reachable, when it writes
//! `credentials.json` instead (basecamp/hey-cli `internal/auth/store.go`, commit 73938bb); `hey
//! auth status` says which. Signing in here insists on the keyring, and `HEY_NO_KEYRING` is never
//! passed on.
//!
//! IDs: a calendar is `hey:<calendar id>`, an event `hey:<event id>@<UTC day it starts on>` (the
//! day `hey event edit` needs to find it), an occurrence of a repeating event
//! `hey:<series id>~<day>`, whose deletes go to the series.

use chrono::{DateTime, Local, NaiveDate, Utc};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::process::Command;
use std::time::Duration;

use crate::config::AccountConfig;
use crate::error::{Error, ErrorKind, Result};
use crate::provider::{self, AccountStatus, Provider, Run, run_command};
use crate::types::*;

pub const COMMAND_ENV: &str = "CLOUD_CALENDAR_HEY_COMMAND";
const TIMEOUT: Duration = Duration::from_secs(90);

pub struct Hey {
    name: String,
    command: String,
    account: Option<String>,
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_string()
}

fn nonempty(s: String) -> Option<String> {
    Some(s).filter(|s| !s.is_empty())
}

fn instant(v: &Value) -> Option<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(v.as_str()?)
        .ok()
        .map(|t| t.with_timezone(&Utc))
}

/// Recording and calendar IDs are int64 in hey-sdk.
fn id_of(v: &Value) -> Option<String> {
    v.as_i64().map(|n| n.to_string())
}

/// An event's span from HEY's `starts_at` / `ends_at` / `all_day`. An all-day event's days are
/// its UTC dates (hey-cli `eventDay`), and its last day is the day `ends_at` falls on, unless
/// it ends exactly at midnight, when it is the day before; no end, or one not after the start,
/// is the start's day alone. This is how hey's own calendar spreads an event over days
/// (hey-cli `internal/tui/calendar_views.go` `eventsByDate`, commit 73938bb).
pub fn span(row: &Value) -> Option<(Time, Time)> {
    let start = instant(&row["starts_at"])?;
    let end = instant(&row["ends_at"]);
    if row["all_day"] == json!(true) {
        let first = start.date_naive();
        let last = match end {
            Some(e) if e > start && e.date_naive() != first => {
                let midnight = e.time() == chrono::NaiveTime::MIN;
                if midnight {
                    e.date_naive() - chrono::Days::new(1)
                } else {
                    e.date_naive()
                }
            }
            _ => first,
        };
        return Some((Time::Date(first), Time::Date(last.max(first) + chrono::Days::new(1))));
    }
    let end = end?;
    Some((Time::At(start), Time::At(end.max(start))))
}

/// The series an occurrence belongs to, from its `occurrence_id` (`<series>_<YYYY-MM-DD>`).
pub fn series_of(row: &Value) -> Option<String> {
    let occ = text(&row["occurrence_id"]);
    let (series, _) = occ.rsplit_once('_')?;
    (!series.is_empty()).then(|| series.to_string())
}

/// The UTC day an event starting at `t` is on, as HEY files it (an all-day event's day is its date).
fn utc_day(t: &Time) -> NaiveDate {
    match t {
        Time::At(t) => t.date_naive(),
        Time::Date(d) => *d,
    }
}

/// `hey event add`/`edit` flags for a span, a timed one in `zone` (an IANA name) and named so.
fn span_args(start: &Time, end: &Time, zone: &(String, chrono_tz::Tz)) -> Vec<String> {
    let day = |d: NaiveDate| d.format("%Y-%m-%d").to_string();
    match (start, end) {
        (Time::Date(s), Time::Date(e)) => {
            let last = (*e - chrono::Days::new(1)).max(*s);
            vec![
                "--all-day".into(),
                "--starts-on".into(),
                day(*s),
                "--ends-on".into(),
                day(last),
            ]
        }
        _ => {
            let (s, e) = (
                start.instant().with_timezone(&zone.1),
                end.instant().with_timezone(&zone.1),
            );
            vec![
                "--time-zone".into(),
                zone.0.clone(),
                "--all-day=false".into(),
                "--starts-on".into(),
                day(s.date_naive()),
                "--start-time".into(),
                s.format("%H:%M").to_string(),
                "--ends-on".into(),
                day(e.date_naive()),
                "--end-time".into(),
                e.format("%H:%M").to_string(),
            ]
        }
    }
}

/// What a row of `hey event week` says of an event beyond a listing's: how it repeats (HEY's own words), who was
/// invited and what they answered, its reminders, and its page in HEY (hey-sdk `generated.Recording`:
/// `recurrence_schedule`, `attendances`, `organizer`, `reminders`, `edit_url`).
fn detail_of(event: Event, row: &Value) -> EventDetail {
    let organizer = text(&row["organizer"]["email_address"]).to_lowercase();
    let attendees = row["attendances"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let email = nonempty(text(&a["email_address"]));
            Attendee {
                name: nonempty(text(&a["name"])),
                organizer: !organizer.is_empty() && email.as_ref().is_some_and(|e| e.to_lowercase() == organizer),
                email,
                answer: answer(a["status"].as_str().unwrap_or_default()),
            }
        })
        .collect();
    let alarms = row["reminders"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            Some(Alarm {
                // `duration` is seconds before the start.
                minutes_before: r["duration"].as_i64()? / 60,
                how: nonempty(text(&r["label"])),
            })
        })
        .collect();
    let schedule = &row["recurrence_schedule"];
    let repeat = nonempty(text(&schedule["description"])).filter(|_| !schedule["kind"].is_null());
    EventDetail {
        repeat,
        attendees,
        alarms,
        // HEY's page of an event is the one that changes it.
        link: nonempty(text(&row["edit_url"])),
        meeting_link: None,
        event,
    }
}

/// The days whose weeks hold an event that starts on UTC day `day`, the likeliest first. The ID's day is UTC's and
/// HEY's week the account's, so at a week's edge the event is in the week beside it; and which day HEY's week begins
/// on is the account's to choose, so the day before and the day after are each asked for, not skipped as days of a
/// week already read.
fn days_near(day: NaiveDate) -> Vec<NaiveDate> {
    [Some(day), day.pred_opt(), day.succ_opt()]
        .into_iter()
        .flatten()
        .collect()
}

impl Hey {
    pub fn new(name: &str, cfg: &AccountConfig) -> Self {
        let command = std::env::var(COMMAND_ENV)
            .ok()
            .filter(|c| !c.trim().is_empty())
            .unwrap_or_else(|| "hey".into());
        Self {
            name: name.into(),
            command,
            account: cfg.account.clone().filter(|a| !a.trim().is_empty()),
        }
    }

    fn fail(&self, kind: ErrorKind, message: impl AsRef<str>) -> Error {
        Error::new(kind, format!("HEY: {}", message.as_ref()))
    }

    /// Runs `hey <args> --json` and returns the envelope's `data`.
    fn run(&self, args: &[String]) -> Result<Value> {
        let mut cmd = Command::new(&self.command);
        cmd.args(args)
            .arg("--json")
            .env("HEY_NONINTERACTIVE", "1")
            .env_remove("HEY_NO_KEYRING");
        if let Some(a) = &self.account {
            cmd.args(["--account", a]);
        }
        let what = args.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
        let (status, stdout, stderr) = match run_command(&mut cmd, None, TIMEOUT) {
            Run::Done { status, stdout, stderr } => (status, stdout, stderr),
            Run::Missing => {
                return Err(self.fail(
                    ErrorKind::AccountUnavailable,
                    format!(
                        "the hey CLI isn't installed (no `{}` on PATH); see https://github.com/basecamp/hey-cli",
                        self.command
                    ),
                ));
            }
            Run::TimedOut => {
                return Err(self.fail(
                    ErrorKind::AccountUnavailable,
                    format!("`hey {what}` took longer than {}s", TIMEOUT.as_secs()),
                ));
            }
            Run::Failed(e) => {
                return Err(self.fail(
                    ErrorKind::AccountUnavailable,
                    format!("could not run {}: {e}", self.command),
                ));
            }
        };
        let envelope: Value = serde_json::from_slice(&stdout).unwrap_or(Value::Null);
        if status.success() && envelope["ok"] == json!(true) {
            return Ok(envelope["data"].clone());
        }
        if status.success() {
            return Err(self.fail(
                ErrorKind::AccountUnavailable,
                format!("`hey {what}` answered something unexpected (a newer hey CLI?)"),
            ));
        }
        // With --json, hey writes its error envelope, indented, to stderr (hey-cli
        // internal/output/writer.go `Err`): `error`, and a `hint` saying what to do.
        let failure: Value = if envelope["ok"] == json!(false) {
            envelope
        } else {
            serde_json::from_str(stderr.trim()).unwrap_or(Value::Null)
        };
        let mut message = text(&failure["error"]);
        if let Some(hint) = nonempty(text(&failure["hint"])).filter(|_| !message.is_empty()) {
            message = format!("{message} ({hint})");
        }
        if message.is_empty() {
            message = stderr
                .lines()
                .map(str::trim)
                .rfind(|l| !l.is_empty())
                .unwrap_or("")
                .to_string();
        }
        if message.is_empty() {
            message = format!("`hey {what}` failed ({status})");
        }
        // hey's exit statuses: 1 usage/conflict, 2 not found, 3 auth, 4 forbidden, 5 rate
        // limited, 6 network, 7 API/server, 8 ambiguous.
        Err(match status.code() {
            Some(3) => self.fail(
                ErrorKind::AccountAuth,
                format!("{message}; run `cloud-calendar account login {}`", self.name),
            ),
            Some(2) => self.fail(ErrorKind::NotFound, message),
            Some(1 | 4 | 8) => self.fail(ErrorKind::BadRequest, message),
            _ => self.fail(ErrorKind::AccountUnavailable, message),
        })
    }

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    /// `hey auth login`: hey opens the browser itself (hey-cli `internal/auth/browser.go`) and
    /// waits for HEY to send it back.
    pub fn login(&self) -> Result<()> {
        let mut cmd = Command::new(&self.command);
        cmd.args(["auth", "login"]).env_remove("HEY_NO_KEYRING");
        if let Some(a) = &self.account {
            cmd.args(["--account", a]);
        }
        match run_command(&mut cmd, None, crate::accounts::SIGN_IN_TIMEOUT) {
            Run::Done { status, .. } if status.success() => Ok(()),
            Run::Done { status, stderr, .. } => Err(self.fail(
                ErrorKind::AccountAuth,
                format!(
                    "`hey auth login` didn't finish ({status}): {}",
                    stderr.lines().last().unwrap_or("")
                ),
            )),
            Run::TimedOut => Err(self.fail(
                ErrorKind::AccountAuth,
                "the HEY sign-in wasn't finished within 10 minutes",
            )),
            Run::Missing => Err(self.fail(
                ErrorKind::AccountUnavailable,
                format!(
                    "the hey CLI isn't installed (no `{}` on PATH); see https://github.com/basecamp/hey-cli",
                    self.command
                ),
            )),
            Run::Failed(e) => Err(self.fail(ErrorKind::AccountUnavailable, e.to_string())),
        }
    }

    pub fn signed_in(&self) -> Result<bool> {
        Ok(self.run(&Self::args(&["auth", "status"]))?["authenticated"] == json!(true))
    }

    /// Fails unless hey keeps its sign-in in the keyring (`hey auth status` → `storage`).
    pub fn check_keyring(&self) -> Result<()> {
        let status = self.run(&Self::args(&["auth", "status"]))?;
        if status["authenticated"] != json!(true) {
            return Err(self.fail(
                ErrorKind::AccountAuth,
                format!(
                    "not signed in: sign in again (`cloud-calendar account login {}`, or in the app)",
                    self.name
                ),
            ));
        }
        match status["storage"].as_str() {
            Some("keyring") => Ok(()),
            _ => Err(self.fail(
                ErrorKind::AccountAuth,
                "hey keeps its sign-in in a plain file (credentials.json) because no keyring was reachable when it signed in; start a keyring (e.g. gnome-keyring), run `hey auth logout`, and sign in again",
            )),
        }
    }

    fn row_event(&self, row: &Value) -> Option<Event> {
        let (start, end) = span(row)?;
        let series = series_of(row).filter(|_| !text(&row["occurrence_id"]).is_empty());
        let recurring = series.is_some() || row["recurring"] == json!(true);
        let local = match &series {
            Some(s) => format!("{s}{}", provider::occurrence_suffix(&start)),
            None if recurring => format!("{}{}", id_of(&row["id"])?, provider::occurrence_suffix(&start)),
            // The UTC day it starts on rides along: `hey event edit <id> <day>` finds an event on
            // that day, where without one it looks only a year either side of today.
            None => format!(
                "{}@{}",
                id_of(&row["id"])?,
                instant(&row["starts_at"])?.date_naive().format("%Y-%m-%d")
            ),
        };
        let cal = &row["calendar"];
        let title = nonempty(text(&row["title"])).unwrap_or_else(|| "(no title)".into());
        Some(Event {
            id: format!("{}:{local}", self.name),
            account: self.name.clone(),
            calendar_id: id_of(&cal["id"])
                .map(|c| format!("{}:{c}", self.name))
                .unwrap_or_default(),
            calendar: text(&cal["name"]),
            color: nonempty(text(&cal["color"])),
            title,
            all_day: start.is_date(),
            start,
            end,
            location: nonempty(text(&row["location"])),
            // An event's notes are hey-sdk's `description` (`notes` is a time track's).
            notes: nonempty(text(&row["description"])),
            recurring,
        })
    }

    /// What an ID reaches: the HEY event id (an occurrence's series), whether it was an
    /// occurrence, and the UTC day the event starts on when the ID carries it (`<id>@YYYY-MM-DD`).
    fn target(&self, id: &str) -> Result<(String, bool, Option<String>)> {
        let local = provider::local_id(&self.name, "HEY", id)?;
        let (base, occurrence) = provider::split_occurrence(local);
        let (base, day) = match base.split_once('@') {
            Some((b, d)) if NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok() => (b, Some(d.to_string())),
            Some(_) => return Err(self.fail(ErrorKind::NotFound, format!("{id} isn't a HEY event ID"))),
            None => (base, None),
        };
        if base.is_empty() || !base.chars().all(|c| c.is_ascii_digit()) {
            return Err(self.fail(ErrorKind::NotFound, format!("{id} isn't a HEY event ID")));
        }
        Ok((base.to_string(), occurrence.is_some(), day))
    }

    /// The UTC day an event's ID says it starts on, as a listing writes it (`<id>@<day>`, or an occurrence's
    /// `~<start>`); None for an ID that says none, or that is not a HEY event's.
    fn day_of(&self, id: &str) -> Option<NaiveDate> {
        let (_, _, day) = self.target(id).ok()?;
        let local = provider::local_id(&self.name, "HEY", id).ok()?;
        match (day, provider::split_occurrence(local).1) {
            (Some(day), _) => NaiveDate::parse_from_str(&day, "%Y-%m-%d").ok(),
            (None, Some(occurrence)) => NaiveDate::parse_from_str(occurrence.get(..8)?, "%Y%m%d").ok(),
            (None, None) => None,
        }
    }
}

impl Provider for Hey {
    fn name(&self) -> &str {
        &self.name
    }

    fn label(&self) -> &str {
        "HEY"
    }

    fn status(&self) -> AccountStatus {
        let mut s = AccountStatus {
            name: self.name.clone(),
            provider: "hey".into(),
            label: "HEY".into(),
            ..Default::default()
        };
        match self.signed_in() {
            Ok(true) => match self.check_keyring() {
                Ok(()) => {
                    s.ok = true;
                    s.detail = format!("signed in via {}", self.command);
                }
                Err(e) => s.detail = e.message,
            },
            Ok(false) => s.detail = format!("not signed in: run `cloud-calendar account login {}`", self.name),
            Err(e) => s.detail = e.message,
        }
        s
    }

    fn sign_in(&self) -> Result<()> {
        self.login()
    }

    fn calendars(&self) -> Result<Vec<Calendar>> {
        let data = self.run(&Self::args(&["calendar", "list"]))?;
        let list = data.as_array().ok_or_else(|| {
            self.fail(
                ErrorKind::AccountUnavailable,
                "unexpected `hey calendar list` output (a newer hey CLI?)",
            )
        })?;
        Ok(list
            .iter()
            .filter_map(|c| {
                let id = id_of(&c["id"])?;
                Some(Calendar {
                    id: format!("{}:{id}", self.name),
                    account: self.name.clone(),
                    name: nonempty(text(&c["name"])).unwrap_or(id),
                    color: nonempty(text(&c["color"])),
                    // HEY refuses events filed to the personal calendar, and to subscriptions.
                    writable: c["owned"] == json!(true) && c["personal"] != json!(true) && c["external"] != json!(true),
                    hidden: false,
                })
            })
            .collect())
    }

    fn events(&self, range: &Range) -> Result<Vec<Event>> {
        // HEY reads by week; one date in each week the range touches.
        let first = range.start.with_timezone(&Local).date_naive();
        let last = (range.end - chrono::Duration::seconds(1))
            .with_timezone(&Local)
            .date_naive()
            .max(first);
        let mut days = Vec::new();
        let mut d = first;
        while d <= last {
            days.push(d);
            d = d + chrono::Days::new(7);
        }
        if days.last() != Some(&last) {
            days.push(last);
        }
        let results = crate::concurrency::map(&days, |d| {
            self.run(&Self::args(&[
                "event",
                "week",
                &d.format("%Y-%m-%d").to_string(),
                "--all",
            ]))
        });
        let (mut out, mut seen) = (Vec::new(), HashSet::new());
        for r in results {
            let data = r.unwrap_or_else(|_| Err(self.fail(ErrorKind::AccountUnavailable, "failed unexpectedly")))?;
            let rows = data.as_array().ok_or_else(|| {
                self.fail(
                    ErrorKind::AccountUnavailable,
                    "unexpected `hey event week` output (a newer hey CLI?)",
                )
            })?;
            for row in rows {
                if let Some(e) = self.row_event(row)
                    && range.overlaps(&e.start, &e.end)
                    && seen.insert(e.id.clone())
                {
                    out.push(e);
                }
            }
        }
        Ok(out)
    }

    /// An event's ID says which day it is on, as a listing writes it: HEY finds no event without one.
    fn is_event_id(&self, id: &str) -> bool {
        self.day_of(id).is_some()
    }

    /// HEY has no read of one event, and no search: the event is found in the week its ID says it starts in, read
    /// as a listing reads it (`hey event week`), which is where the ID came from.
    fn event(&self, id: &str) -> Result<EventDetail> {
        self.target(id)?;
        let day = self.day_of(id).ok_or_else(|| {
            Error::bad_request(format!(
                "HEY: {id} doesn't say which day the event is on; use the ID a listing gives it (hey:<id>@<day>)"
            ))
        })?;
        for near in days_near(day) {
            let data = self.run(&Self::args(&[
                "event",
                "week",
                &near.format("%Y-%m-%d").to_string(),
                "--all",
            ]))?;
            let found = data
                .as_array()
                .into_iter()
                .flatten()
                .find_map(|row| Some((self.row_event(row).filter(|e| e.id == id)?, row)));
            if let Some((event, row)) = found {
                return Ok(detail_of(event, row));
            }
        }
        Err(self.fail(
            ErrorKind::NotFound,
            format!("no event {id} in the week of {day} (moved or deleted?)"),
        ))
    }

    fn create(&self, event: &NewEvent) -> Result<String> {
        check_span(&event.start, &event.end)?;
        let cal = provider::local_id(&self.name, "HEY", &event.calendar_id)?;
        // `--title=` keeps a title that starts with "-" from being read as a flag.
        let mut args = Self::args(&["event", "add", &format!("--title={}", event.title), "--calendar", cal]);
        args.extend(
            span_args(&event.start, &event.end, &crate::icloud::zone()?)
                .into_iter()
                .filter(|a| a != "--all-day=false"),
        );
        if let Some(l) = event.location.as_deref().filter(|l| !l.trim().is_empty()) {
            args.extend(["--location".into(), l.to_string()]);
        }
        if let Some(n) = event.notes.as_deref().filter(|n| !n.trim().is_empty()) {
            args.extend(["--notes".into(), n.to_string()]);
        }
        let data = self.run(&args)?;
        let id = id_of(&data["id"]).ok_or_else(|| {
            self.fail(
                ErrorKind::AccountUnavailable,
                "`hey event add` didn't say which event it made",
            )
        })?;
        Ok(format!(
            "{}:{id}@{}",
            self.name,
            utc_day(&event.start).format("%Y-%m-%d")
        ))
    }

    fn update(&self, id: &str, change: &EventChange) -> Result<String> {
        let (target, occurrence, day) = self.target(id)?;
        if occurrence {
            return Err(Error::bad_request(
                "HEY: a repeating HEY event can't be changed here yet; change it in HEY",
            ));
        }
        let mut args = Self::args(&["event", "edit", &target]);
        args.extend(day.clone());
        // Its ID afterwards: a move to another day changes the day the ID carries.
        let mut new_id = id.to_string();
        let base_len = args.len();
        if let Some(t) = &change.title {
            args.push(format!("--title={t}"));
        }
        if let Some(l) = &change.location {
            args.extend(["--location".into(), l.trim().to_string()]);
        }
        if let Some(n) = &change.notes {
            args.extend(["--notes".into(), n.trim().to_string()]);
        }
        if change.moves() {
            // HEY has no read of one event to keep its length from, so a move names both ends.
            let (Some(s), Some(e)) = (change.start, change.end) else {
                return Err(Error::bad_request(
                    "HEY: give both the new start and the new end to move a HEY event",
                ));
            };
            check_span(&s, &e)?;
            args.extend(span_args(&s, &e, &crate::icloud::zone()?));
            new_id = format!("{}:{target}@{}", self.name, utc_day(&s).format("%Y-%m-%d"));
        }
        if args.len() == base_len {
            return Ok(new_id);
        }
        self.run(&args).map(|_| new_id)
    }

    fn delete(&self, id: &str) -> Result<()> {
        let (target, _, _) = self.target(id)?;
        self.run(&Self::args(&["event", "delete", &target])).map(|_| ())
    }

    /// hey 1.7 resends the whole event on any edit (HEY clears what a write leaves out): HEY
    /// serves notes back as plain text, no countdown at all, and no attached email you can't read
    /// (`hey event edit --help`).
    fn edit_caveat(&self) -> Option<&'static str> {
        Some(
            "editing a HEY event removes its countdown, flattens its notes' formatting and detaches an attached email you can't read (HEY's CLI resends the whole event)",
        )
    }

    fn series_support(&self) -> provider::SeriesSupport {
        provider::SeriesSupport {
            edit: false,
            delete: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    /// HEY's week may begin on a Sunday: an event of Saturday evening west of UTC has Sunday's day in its ID, and
    /// is in the week Saturday names, which Monday's week of the same Sunday is not.
    #[test]
    fn an_event_is_looked_for_in_the_week_of_its_day_and_of_the_days_beside_it() {
        let d = |day| NaiveDate::from_ymd_opt(2026, 10, day).unwrap();
        // Sunday 18 October: Saturday is asked for though it is of the same Monday-to-Sunday week.
        assert_eq!(days_near(d(18)), [d(18), d(17), d(19)]);
        assert_eq!(
            days_near(NaiveDate::MAX),
            [NaiveDate::MAX, NaiveDate::MAX.pred_opt().unwrap()]
        );
    }

    /// What `open` takes for a HEY event is what `event show` can find: an ID that says a day.
    #[test]
    fn a_hey_event_id_says_the_day_the_event_is_on() {
        let hey = Hey {
            name: "hey".into(),
            command: "hey".into(),
            account: None,
        };
        let d = NaiveDate::from_ymd_opt(2026, 10, 13);
        assert_eq!(hey.day_of("hey:401@2026-10-13"), d);
        assert_eq!(hey.day_of("hey:500~20261013T060000Z"), d);
        assert_eq!(hey.day_of("hey:500~20261013"), d);
        for id in [
            "hey:401",
            "hey:11",
            "hey:500~abcdefgh",
            "hey:500~abcdefghabcdefgh",
            "hey:500~20261313",
            "hey:x@2026-10-13",
            "hey:401@soon",
            "icloud:401@2026-10-13",
        ] {
            assert_eq!(hey.day_of(id), None, "{id}");
            assert!(!hey.is_event_id(id), "{id}");
        }
        assert!(hey.is_event_id("hey:401@2026-10-13") && hey.is_event_id("hey:500~20261013T060000Z"));
    }

    #[test]
    fn all_day_days_follow_heys_own_calendar() {
        let d = |day| Time::Date(NaiveDate::from_ymd_opt(2026, 10, day).unwrap());
        let row = |s: &str, e: &str| json!({"all_day": true, "starts_at": s, "ends_at": e});
        // Ending at midnight: the day before is the last. Ending inside a day: that day is.
        assert_eq!(
            span(&row("2026-10-15T00:00:00Z", "2026-10-18T00:00:00Z")).unwrap(),
            (d(15), d(18))
        );
        assert_eq!(
            span(&row("2026-10-15T00:00:00Z", "2026-10-17T23:59:59Z")).unwrap(),
            (d(15), d(18))
        );
        // No real end: the start's day alone.
        assert_eq!(
            span(&row("2026-10-15T00:00:00Z", "2026-10-15T00:00:00Z")).unwrap(),
            (d(15), d(16))
        );
        let timed = json!({"starts_at": "2026-10-09T14:00:00+02:00", "ends_at": "2026-10-09T15:00:00+02:00"});
        assert_eq!(
            span(&timed).unwrap().0,
            Time::At(Utc.with_ymd_and_hms(2026, 10, 9, 12, 0, 0).unwrap())
        );
    }
}
