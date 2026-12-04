mod agent_skill;
mod cli;
mod render;
mod sources;

use clap::Parser;
use cloud_calendar_api::{self as api, Calendars, Error, ErrorKind, EventChange, NewEvent, Range, config, provider};
use serde_json::{Value, json};
use std::io::{IsTerminal, Write};

use cli::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Human,
    Json,
    Quiet,
    Ids,
    Count,
}

impl Mode {
    fn from(g: &GlobalArgs) -> Self {
        if g.ids_only {
            Mode::Ids
        } else if g.count {
            Mode::Count
        } else if g.quiet {
            Mode::Quiet
        } else if g.json {
            Mode::Json
        } else if g.styled || std::io::stdout().is_terminal() {
            Mode::Human
        } else {
            Mode::Json
        }
    }
}

/// A command's result: data for machines, text for people, and accounts that failed on the way.
pub struct Out {
    pub data: Value,
    pub summary: String,
    pub human: String,
    pub ids: Vec<String>,
    pub warnings: Vec<api::AccountWarning>,
    /// The events it shows, and how: what is said where `GHOST_SOURCES` names a file, unless only their number is
    /// printed (`--count`), which shows none of them.
    pub shown: Option<(sources::How, Vec<api::Event>)>,
}

impl Out {
    fn new(data: Value, summary: impl Into<String>) -> Self {
        let summary = summary.into();
        Self {
            data,
            human: summary.clone(),
            summary,
            ids: Vec::new(),
            warnings: Vec::new(),
            shown: None,
        }
    }
}

/// Omarchy's command-line contract: 0 is success and 1 any failure. What went wrong is the error's `code`
/// (`ErrorKind::code`, or `usage`), which the JSON error on stderr carries, not the exit status.
const FAILURE: i32 = 1;

/// Writes a failure to stderr, as JSON unless output is text, and exits 1. stdout carries only successful output, so
/// a caller that pipes it never mistakes an error for data.
fn fail(json: bool, error: Value) -> ! {
    if json {
        eprintln!("{}", json!({ "ok": false, "error": error }));
    } else {
        eprintln!("error: {}", error["message"].as_str().unwrap_or_default());
    }
    std::process::exit(FAILURE);
}

const SKILL: agent_skill::Skill = agent_skill::Skill {
    name: "cloud-calendar",
    body: include_str!("../../../skills/cloud-calendar/SKILL.md"),
    cli: "cloud-calendar",
    version: env!("CARGO_PKG_VERSION"),
    adopts_legacy: false,
};

/// Parses the command line; a usage error is a JSON error (code `usage`) on stderr unless output is text, and exits 1
/// either way. Help and the version are successes.
fn parse() -> Cli {
    match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            use clap::error::ErrorKind as Clap;
            let raw: Vec<String> = std::env::args().skip(1).collect();
            let text = raw.iter().any(|a| a == "--styled")
                || (std::io::stdout().is_terminal() && !raw.iter().any(|a| a == "--json"));
            if matches!(e.kind(), Clap::DisplayHelp | Clap::DisplayVersion) {
                e.exit();
            }
            if text {
                // clap's own rendering, with its suggestions, but not its exit status 2.
                let _ = e.print();
                std::process::exit(FAILURE);
            }
            let rendered = e.render().to_string();
            let message = rendered
                .lines()
                .next()
                .unwrap_or("invalid arguments")
                .trim_start_matches("error: ")
                .trim();
            let hint = "run `cloud-calendar --help` or `cloud-calendar <command> --help`";
            fail(true, json!({ "code": "usage", "message": message, "hint": hint }));
        }
    }
}

fn main() {
    let cli = parse();
    let mode = Mode::from(&cli.global);
    if let Some(home) = agent_skill::home() {
        agent_skill::refresh(&home, &SKILL);
    }
    let Some(command) = cli.command else {
        let _ = <Cli as clap::CommandFactory>::command().print_help();
        return;
    };
    if let Command::Skill { command: None } = command {
        print!("{}", SKILL.body);
        return;
    }
    // A stream, not an answer: lines as they happen, and no envelope after them.
    if let Command::Watch {
        since,
        interval,
        max_polls,
    } = command
    {
        if let Err(e) = watch(since, interval, max_polls) {
            fail(
                mode != Mode::Human,
                json!({ "code": e.kind.code(), "message": e.message }),
            );
        }
        return;
    }
    // Checked before anything is opened, and refused as a mistake in the command, not as a failure of an account.
    if let Command::Open { id: Some(id) } = &command
        && let Err(message) = openable(id)
    {
        let hint = "event IDs are <account>:<id>, as `cloud-calendar search --ids-only` prints them";
        fail(
            mode != Mode::Human,
            json!({ "code": "usage", "message": message, "hint": hint }),
        );
    }
    match run(command) {
        Ok(out) => {
            if let Some((how, events)) = out.shown.as_ref().filter(|_| mode != Mode::Count) {
                sources::say(events, *how);
            }
            let mut stdout = std::io::stdout().lock();
            let _ = match mode {
                Mode::Human => {
                    for w in &out.warnings {
                        eprintln!("warning: {}: {}", w.account, w.message);
                    }
                    writeln!(stdout, "{}", out.human.trim_end())
                }
                Mode::Json => writeln!(
                    stdout,
                    "{}",
                    json!({ "ok": true, "data": out.data, "summary": out.summary, "meta": { "warnings": out.warnings } })
                ),
                Mode::Quiet => writeln!(stdout, "{}", out.data),
                Mode::Ids => out.ids.iter().try_for_each(|i| writeln!(stdout, "{i}")),
                Mode::Count => writeln!(stdout, "{}", out.data.as_array().map(Vec::len).unwrap_or(out.ids.len())),
            };
            if mode != Mode::Human {
                for w in &out.warnings {
                    eprintln!("warning: {}: {}", w.account, w.message);
                }
            }
        }
        Err(e) => fail(
            mode != Mode::Human,
            json!({ "code": e.kind.code(), "message": e.message }),
        ),
    }
}

/// `watch`: follow the calendars and print each line, flushed, until the reader is gone.
fn watch(since: Option<i64>, interval: u64, max_polls: Option<u64>) -> api::Result<()> {
    if !(1..=3600).contains(&interval) {
        return Err(Error::bad_request(format!(
            "--interval must be 1 to 3600 seconds, not {interval}"
        )));
    }
    let since = match since {
        None => None,
        Some(ms) => Some(
            chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms)
                .ok_or_else(|| Error::bad_request(format!("--since must be a time in Unix milliseconds, not {ms}")))?,
        ),
    };
    let (config, calendars) = load()?;
    need_accounts(&calendars)?;
    api::watch::follow(
        &calendars,
        &config.notify_minutes(),
        since,
        std::time::Duration::from_secs(interval),
        max_polls,
        |line| {
            let mut stdout = std::io::stdout().lock();
            let said = serde_json::to_string(line).unwrap_or_default();
            writeln!(stdout, "{said}").and_then(|()| stdout.flush()).is_ok()
        },
    );
    Ok(())
}

fn today() -> chrono::NaiveDate {
    chrono::Local::now().date_naive()
}

fn load() -> api::Result<(api::Config, Calendars)> {
    let config = config::load()?;
    let calendars = Calendars::from_config(&config);
    Ok((config, calendars))
}

fn need_accounts(c: &Calendars) -> api::Result<()> {
    if c.is_empty() && c.broken.is_empty() {
        return Err(Error::new(
            ErrorKind::Config,
            "no calendar accounts linked yet; add one with `cloud-calendar account add icloud|google|hey`",
        ));
    }
    Ok(())
}

fn run(command: Command) -> api::Result<Out> {
    match command {
        Command::Open { id } => open_window(id.as_deref()),
        Command::Search(a) => search(a),
        Command::Status => status(),
        Command::Account(a) => account(a),
        Command::Calendars => {
            let (_, c) = load()?;
            need_accounts(&c)?;
            let l = c.calendars();
            let mut out = Out::new(
                serde_json::to_value(&l.items).unwrap_or_default(),
                format!("{} calendars", l.items.len()),
            );
            out.human = render::calendars(&l.items);
            out.ids = l.items.iter().map(|c| c.id.clone()).collect();
            out.warnings = l.warnings;
            Ok(out)
        }
        Command::Agenda(a) => {
            if !(1..=366).contains(&a.days) {
                return Err(Error::bad_request(format!("--days must be 1 to 366, not {}", a.days)));
            }
            let from = api::time::parse_date(&a.from, today())?;
            agenda(Range::days(from, a.days)?, format!("{} days from {from}", a.days))
        }
        Command::Today => agenda(Range::days(today(), 1)?, format!("today, {}", today())),
        Command::Week { date } => {
            let day = match date {
                Some(d) => api::time::parse_date(&d, today())?,
                None => today(),
            };
            let monday = day
                .checked_sub_days(chrono::Days::new(u64::from(
                    chrono::Datelike::weekday(&day).num_days_from_monday(),
                )))
                .ok_or_else(|| Error::bad_request(format!("the week of {day} is out of range")))?;
            agenda(Range::days(monday, 7)?, format!("the week of {monday}"))
        }
        Command::Event(e) => event(e),
        Command::Skill { command } => skill(command),
        Command::Notify { refresh } => {
            let (config, c) = load()?;
            let report = api::notify::run(&c, &config.notify_minutes(), chrono::Utc::now(), refresh);
            let mut out = Out::new(
                serde_json::to_value(&report).unwrap_or_default(),
                format!("{} notifications sent", report.sent.len()),
            );
            out.ids = report.sent.iter().map(|s| s.id.clone()).collect();
            out.warnings = report.warnings;
            Ok(out)
        }
        Command::Watch { .. } => unreachable!("watch streams from main"),
    }
}

/// Where the desktop app's binary is, for `open`: `CLOUD_CALENDAR_GTK_BINARY` when set (the tests' stand-in), else
/// under `lib/cloud-calendar/` beside this command's `bin/` (`/usr/lib/cloud-calendar/cloud-calendar-gtk` for
/// `/usr/bin/cloud-calendar`), else next to this command, as `cargo build` leaves the two in `target/`. The package's
/// own `/usr/bin/cloud-calendar-gtk` is the old name kept for key bindings, which runs `open`: it is never the one
/// found, being looked for only after `lib`.
fn gtk_binary() -> Vec<std::path::PathBuf> {
    if let Some(binary) = std::env::var_os("CLOUD_CALENDAR_GTK_BINARY").filter(|b| !b.is_empty()) {
        return vec![binary.into()];
    }
    let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
    else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    if let Some(prefix) = dir.parent() {
        candidates.push(prefix.join("lib/cloud-calendar/cloud-calendar-gtk"));
    }
    candidates.push(dir.join("cloud-calendar-gtk"));
    candidates
}

/// Whether `open` may hand `id` to the window: it is written as an event's ID is, and a linked account takes it for
/// one of its events. Else what to say. No account is asked: an event deleted since is the window's to say.
fn openable(id: &str) -> Result<(), String> {
    if !provider::valid_event_id(id) {
        return Err(format!("`open` takes an event's ID, and {id:?} is not one"));
    }
    let calendars = load().map_err(|e| e.message)?.1;
    if !calendars.is_event_id(id) {
        return Err(format!(
            "`open` takes an event's ID, and {id:?} is not an event of a linked account"
        ));
    }
    Ok(())
}

/// Becomes the desktop app: the CLI links no GTK, so the window is the app's binary, run in this process's place. It
/// presents the window that is already open, if there is one, and with an event's ID (which `openable` passed) the
/// app is given `open <id>`, and shows that event. It returns only when the app could not be started.
fn open_window(event: Option<&str>) -> api::Result<Out> {
    use std::os::unix::process::CommandExt;
    let candidates = gtk_binary();
    let Some(binary) = candidates.iter().find(|b| b.is_file()) else {
        let looked: Vec<String> = candidates.iter().map(|c| c.display().to_string()).collect();
        return Err(Error::new(
            ErrorKind::Config,
            format!("the desktop app is not installed (looked for {})", looked.join(", ")),
        ));
    };
    let mut app = std::process::Command::new(binary);
    if let Some(id) = event {
        app.args(["open", id]);
    }
    let error = app.exec();
    Err(Error::new(
        ErrorKind::Config,
        format!("could not start the desktop app {}: {error}", binary.display()),
    ))
}

fn agenda(range: Range, what: String) -> api::Result<Out> {
    let (_, c) = load()?;
    need_accounts(&c)?;
    let l = c.events(&range);
    let mut out = Out::new(
        serde_json::to_value(&l.items).unwrap_or_default(),
        format!("{} events in {what}", l.items.len()),
    );
    out.human = render::agenda(&l.items, &range);
    out.ids = l.items.iter().map(|e| e.id.clone()).collect();
    out.warnings = l.warnings;
    out.shown = Some((sources::How::Listed, l.items));
    Ok(out)
}

/// The longest window a search reads, in days: ten years.
const SEARCH_DAYS: i64 = 3660;

fn search(a: SearchArgs) -> api::Result<Out> {
    if !(1..=500).contains(&a.limit) {
        return Err(Error::bad_request(format!("--limit must be 1 to 500, not {}", a.limit)));
    }
    let words: Vec<String> = a
        .words
        .iter()
        .flat_map(|w| w.split_whitespace())
        .map(str::to_lowercase)
        .collect();
    let today = today();
    let out_of_range = || Error::bad_request("a year from today is out of range");
    let since = match &a.since {
        Some(day) => api::time::parse_date(day, today)?,
        None => today
            .checked_sub_months(chrono::Months::new(12))
            .ok_or_else(out_of_range)?,
    };
    let before = match &a.before {
        Some(day) => api::time::parse_date(day, today)?,
        None => today
            .checked_add_months(chrono::Months::new(12))
            .ok_or_else(out_of_range)?,
    };
    let days = (before - since).num_days();
    if days < 1 {
        return Err(Error::bad_request(format!(
            "--since ({since}) must be before --before ({before}); give both to look outside the year back and the year ahead"
        )));
    }
    if days > SEARCH_DAYS {
        return Err(Error::bad_request(format!(
            "{since} to {before} is more than ten years; give a shorter --since and --before"
        )));
    }
    let range = Range::days(since, days as u32)?;
    let (_, c) = load()?;
    need_accounts(&c)?;
    let c = match &a.account {
        Some(account) => c.only(account)?,
        None => c,
    };
    // The calendar asked for, by its ID or its name: named wrongly it is a mistake to say, not no events.
    let mut warnings = Vec::new();
    let calendars = match &a.calendar {
        None => None,
        Some(wanted) => {
            let l = c.calendars();
            let named: Vec<&api::Calendar> = l
                .items
                .iter()
                .filter(|cal| cal.id == *wanted || cal.name.to_lowercase() == wanted.to_lowercase())
                .collect();
            // No event of a calendar switched off in its account's own app is read: that is not "no events".
            if let Some(hidden) = named.first().filter(|_| named.iter().all(|cal| cal.hidden)) {
                return Err(Error::bad_request(format!(
                    "calendar \"{wanted}\" is hidden in {}'s own calendar app, so its events are not read; show it there to search it",
                    hidden.account
                )));
            }
            let ids: Vec<String> = named.iter().map(|cal| cal.id.clone()).collect();
            if ids.is_empty() && l.warnings.is_empty() {
                return Err(Error::new(
                    ErrorKind::NotFound,
                    format!("no calendar \"{wanted}\" (see `cloud-calendar calendars`)"),
                ));
            }
            warnings = l.warnings;
            Some(ids)
        }
    };
    let mut l = c.search(&words, &range, chrono::Utc::now());
    if let Some(ids) = &calendars {
        l.items.retain(|e| ids.contains(&e.calendar_id));
    }
    for w in l.warnings {
        if !warnings.contains(&w) {
            warnings.push(w);
        }
    }
    let found = l.items.len();
    l.items.truncate(a.limit);
    let mut summary = if found > l.items.len() {
        format!("the first {} of {found} events", l.items.len())
    } else {
        format!("{found} events")
    };
    if !words.is_empty() {
        summary.push_str(&format!(" with \"{}\"", words.join(" ")));
    }
    if let Some(wanted) = &a.calendar {
        summary.push_str(&format!(" in calendar {wanted}"));
    }
    if let Some(account) = &a.account {
        summary.push_str(&format!(" of {account}"));
    }
    summary.push_str(&format!(" from {since} to {before}"));
    if a.since.is_none() && a.before.is_none() {
        summary.push_str(" (one year back to one year ahead)");
    }
    let mut unsearched: Vec<&str> = Vec::new();
    for w in &warnings {
        if !unsearched.contains(&w.account.as_str()) {
            unsearched.push(&w.account);
        }
    }
    if !unsearched.is_empty() {
        summary.push_str(&format!("; not searched: {}", unsearched.join(", ")));
    }
    let mut out = Out::new(serde_json::to_value(&l.items).unwrap_or_default(), summary);
    out.human = format!("{}{}", render::found(&l.items), out.summary);
    out.ids = l.items.iter().map(|e| e.id.clone()).collect();
    out.warnings = warnings;
    out.shown = Some((sources::How::Listed, l.items));
    Ok(out)
}

fn status() -> api::Result<Out> {
    let (config, c) = load()?;
    let statuses = c.statuses();
    let path = config::path();
    let data = json!({
        "config": path,
        "notify_minutes": config.notify_minutes(),
        "accounts": statuses,
        "broken": c.broken,
    });
    let mut out = Out::new(
        data,
        format!(
            "{} accounts, {} working",
            statuses.len(),
            statuses.iter().filter(|s| s.ok).count()
        ),
    );
    out.human = format!("config: {}\n{}", path.display(), render::accounts(&statuses, &c.broken));
    Ok(out)
}

fn skill(command: Option<SkillCommand>) -> api::Result<Out> {
    let home = agent_skill::home()
        .ok_or_else(|| Error::new(ErrorKind::Config, "no home directory to install the skill into"))?;
    let (result, done, summary) = match command {
        Some(SkillCommand::Remove) => (
            agent_skill::remove(&home, &SKILL),
            "Removed",
            "Removed the cloud-calendar skill",
        ),
        _ => (
            agent_skill::install(&home, &SKILL),
            "Installed",
            "Installed the cloud-calendar skill",
        ),
    };
    let o = result.map_err(|e| {
        let kind = if e.kind() == std::io::ErrorKind::AlreadyExists {
            ErrorKind::BadRequest
        } else {
            ErrorKind::Config
        };
        Error::new(kind, e.to_string())
    })?;
    let mut out = Out::new(json!({ "paths": o.paths, "notices": o.notices }), summary);
    let mut lines: Vec<String> = o.paths.iter().map(|p| format!("{done} {}", p.display())).collect();
    lines.extend(o.notices);
    out.human = if lines.is_empty() {
        "Nothing to do.".into()
    } else {
        lines.join("\n")
    };
    Ok(out)
}

fn account(a: AccountCommand) -> api::Result<Out> {
    match a {
        AccountCommand::List => {
            let (_, c) = load()?;
            let statuses = c.statuses();
            let mut out = Out::new(json!(statuses), format!("{} accounts", statuses.len()));
            out.human = render::accounts(&statuses, &c.broken);
            out.ids = statuses.iter().map(|s| s.name.clone()).collect();
            Ok(out)
        }
        AccountCommand::Add(args) => {
            if args.address.is_some() && args.provider != "google" {
                return Err(Error::bad_request("--address is for google"));
            }
            let link = match args.provider.as_str() {
                "icloud" => api::accounts::Link::ICloud,
                "google" => api::accounts::Link::Google {
                    address: args.address.clone(),
                    browser: false,
                },
                "hey" => api::accounts::Link::Hey {
                    account: args.hey_account.clone(),
                },
                other => {
                    let known: Vec<_> = provider::KNOWN_PROVIDERS
                        .iter()
                        .map(|(p, d)| format!("{p} ({d})"))
                        .collect();
                    return Err(Error::bad_request(format!(
                        "unknown provider \"{other}\"; one of: {}",
                        known.join(", ")
                    )));
                }
            };
            let (name, note) = api::accounts::add(args.name.as_deref(), link)?;
            Ok(Out::new(
                json!({ "name": name, "config": config::path() }),
                format!("linked {name}: {note}"),
            ))
        }
        AccountCommand::Login { name } => {
            let note = api::accounts::login(&name)?;
            Ok(Out::new(json!({ "name": name }), note))
        }
        AccountCommand::Remove { name, yes } => {
            if !yes {
                return Err(Error::bad_request(format!(
                    "removing {name} forgets what Cloud Calendar kept for it; run again with --yes"
                )));
            }
            let note = api::accounts::remove(&name)?;
            Ok(Out::new(json!({ "name": name }), note))
        }
    }
}

fn event(e: EventCommand) -> api::Result<Out> {
    let (_, c) = load()?;
    need_accounts(&c)?;
    let today = today();
    match e {
        EventCommand::Show { id } => {
            let shown = c.event(&id)?;
            let mut out = Out::new(
                serde_json::to_value(&shown).unwrap_or_default(),
                format!(
                    "\"{}\" ({} – {})",
                    shown.event.title, shown.event.start, shown.event.end
                ),
            );
            out.human = render::event(&shown);
            out.ids = vec![shown.event.id.clone()];
            out.shown = Some((sources::How::Read, vec![shown.event]));
            Ok(out)
        }
        EventCommand::Add(a) => {
            let start = api::time::parse_time(&a.start, today)?;
            let end = match (&a.end, &a.length) {
                (Some(e), _) => api::time::parse_time(e, start.local_date())?,
                (None, Some(l)) => api::time::add_length(&start, api::time::parse_length(l)?)?,
                (None, None) => {
                    api::time::add_length(&start, chrono::Duration::hours(if start.is_date() { 24 } else { 1 }))?
                }
            };
            api::check_span(&start, &end)?;
            let id = c.create(&NewEvent {
                calendar_id: a.calendar,
                title: a.title.clone(),
                start,
                end,
                location: a.location,
                notes: a.notes,
            })?;
            let mut out = Out::new(json!({ "id": id }), format!("added \"{}\" ({start} – {end})", a.title));
            out.ids = vec![id];
            Ok(out)
        }
        EventCommand::Edit(a) => {
            let start = a
                .start
                .as_deref()
                .map(|s| api::time::parse_time(s, today))
                .transpose()?;
            let end = a
                .end
                .as_deref()
                .map(|s| api::time::parse_time(s, start.map(|s| s.local_date()).unwrap_or(today)))
                .transpose()?;
            let change = EventChange {
                title: a.title,
                start,
                end,
                location: a.location,
                notes: a.notes,
            };
            if change.is_empty() {
                return Err(Error::bad_request(
                    "nothing to change: give --title, --start, --end, --location or --notes",
                ));
            }
            let id = c.update(&a.id, &change)?;
            let caveat = c.edit_caveat(&a.id);
            let summary = if id == a.id {
                format!("changed {id}")
            } else {
                format!("changed {} (now {id})", a.id)
            };
            let mut out = Out::new(json!({ "id": id }), summary);
            if let Some(message) = caveat {
                let account = a.id.split_once(':').map(|(n, _)| n).unwrap_or_default().to_string();
                out.warnings.push(api::AccountWarning {
                    account,
                    code: "edit_side_effects".into(),
                    message,
                });
            }
            out.ids = vec![id];
            Ok(out)
        }
        EventCommand::Delete { id, yes } => {
            let series = provider::split_occurrence(id.split_once(':').map(|(_, l)| l).unwrap_or(""))
                .1
                .is_some();
            if series {
                let (support, label) = c.series_support(&id)?;
                if !support.delete {
                    return Err(Error::bad_request(format!(
                        "{id} is a repeating {label} event, which Cloud Calendar can't delete; delete it in {label}"
                    )));
                }
            }
            if !yes {
                let what = if series {
                    "every occurrence of this repeating event"
                } else {
                    "this event"
                };
                return Err(Error::bad_request(format!("this deletes {what}; run again with --yes")));
            }
            c.delete(&id)?;
            let summary = if series {
                format!("deleted the series {id} belongs to")
            } else {
                format!("deleted {id}")
            };
            let mut out = Out::new(json!({ "id": id, "series": series }), summary);
            out.ids = vec![id];
            Ok(out)
        }
    }
}
