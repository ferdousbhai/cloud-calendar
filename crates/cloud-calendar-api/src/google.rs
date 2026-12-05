//! Google Calendar through Google's Workspace CLI `gws` (github.com/googleworkspace/cli): every
//! call is a raw Calendar API request, `gws calendar <resource> <method> --params '<json>'
//! [--json '<body>']`, whose JSON answer is mapped into cloud-calendar's types. gws owns the
//! tokens; cloud-calendar never sees one.
//!
//! Isolation, as cloud-mail does for Gmail: gws runs with its config directory set to
//! cloud-calendar's own (`~/.config/cloud-calendar/gws/<account>`) and no way to fall back to
//! Application Default Credentials, so a gws setup of your own is never read or changed.
//!
//! Where gws keeps the sign-in: `credentials.enc` in that directory, encrypted with a key gws
//! keeps in `.encryption_key` beside it. gws can't keep that key only in the keyring on Linux:
//! its "keyring" backend still writes and reads the file there, because its keyring crate is built
//! without a Secret Service backend on Linux (googleworkspace/cli
//! `crates/google-workspace-cli/src/credential_store.rs`, `resolve_key`, commit a3768d0). So the
//! "file" backend is used, which is what gws does on Linux anyway, without touching the one
//! keyring entry a gws of your own uses.
//!
//! Sign-in: `gws auth login --scopes <SIGN_IN_SCOPES>` with Cloud Calendar's built-in Google OAuth
//! client (see `GOOGLE_CLIENT_ID`), as cloud-mail signs in to Gmail: one browser sign-in, nothing
//! to set up in Google Cloud.
//!
//! One sign-in for the Cloud apps: Cloudmail, Cloud Calendar and Cloud Contacts sign in with the
//! same client and each asks Google for what all three use (`SIGN_IN_SCOPES`). Before opening the
//! browser, an account that isn't signed in looks at the other two apps' gws directories and, when
//! one address there works and covers `SCOPES`, copies gws's two files from it (`adopt`). It is a
//! copy: each app's directory stays its own, and signing out of one app leaves the others signed in.
//!
//! Several Google accounts: each is an account of its own name, and its address is kept beside its
//! sign-in (`ADDRESS_FILE`). A new account takes over the first sign-in of an address not linked
//! here yet; one that is signed in again takes over only its own address.
//!
//! IDs: a calendar is `google:<calendarId>`, an event `google:<calendarId>/<eventId>`; listings
//! expand repeating events (`singleEvents`), and an occurrence's edits and deletes go to its series
//! (`recurringEventId`). One event in full is `events get` (an occurrence's rule from its series, the calendar's
//! default reminders from the calendar list); a search reads its window as a listing does, since Google's own search (`q`) finds whole words only. Only calendars shown in Google Calendar are read: `selected` true (Google
//! omits it for a hidden calendar).

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{Map, Value, json};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::config::AccountConfig;
use crate::error::{Error, ErrorKind, Result};
use crate::provider::{self, AccountStatus, Provider, Run, run_command};
use crate::types::*;

pub const COMMAND_ENV: &str = "CLOUD_CALENDAR_GWS_COMMAND";
/// Cloud Calendar's own Google OAuth client, a "Desktop app" client in cloud-mail's Google Cloud
/// project with the Google Calendar API enabled. Google treats a desktop client's secret as
/// public, so it ships in the binary, as cloud-mail's does. `CLOUD_CALENDAR_GOOGLE_CLIENT_ID` /
/// `_SECRET`, both set, use another client instead.
pub const GOOGLE_CLIENT_ID: &str = "858534886670-37fmq8bl312beufkc420h9nvtjrb4l0d.apps.googleusercontent.com";
pub const GOOGLE_CLIENT_SECRET: &str = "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";
pub const CLIENT_ID_ENV: &str = "CLOUD_CALENDAR_GOOGLE_CLIENT_ID";
pub const CLIENT_SECRET_ENV: &str = "CLOUD_CALENDAR_GOOGLE_CLIENT_SECRET";
/// The program that opens the sign-in link (default: xdg-open).
pub const BROWSER_ENV: &str = "CLOUD_CALENDAR_BROWSER";
/// What Cloud Calendar uses: events on your calendars, and the list of calendars.
pub const SCOPES: [&str; 2] = [
    "https://www.googleapis.com/auth/calendar.events",
    "https://www.googleapis.com/auth/calendar.calendarlist.readonly",
];
/// What the browser sign-in asks for: `SCOPES`, Cloudmail's (Gmail and its filters) and Cloud
/// Contacts', so the sign-in serves all three apps. The same list is in each of them.
pub const SIGN_IN_SCOPES: &str = "https://www.googleapis.com/auth/gmail.modify,https://www.googleapis.com/auth/gmail.settings.basic,https://www.googleapis.com/auth/calendar.events,https://www.googleapis.com/auth/calendar.calendarlist.readonly,https://www.googleapis.com/auth/contacts";
/// The other Cloud apps whose Google sign-in can be taken over: the directory under
/// `~/.config` that holds their `gws/<account>`, and the app's name.
const SIBLINGS: [(&str, &str); 2] = [("cloudmail", "Cloudmail"), ("cloud-contacts", "Cloud Contacts")];
pub const INSTALL_HINT: &str = "install Google's Workspace CLI: `npm install -g @googleworkspace/cli` (or a release binary from https://github.com/googleworkspace/cli/releases)";

/// The key gws encrypts `credentials.enc` with, beside it.
const KEY_FILE: &str = ".encryption_key";
/// The address an account is signed in to, kept beside gws's files.
const ADDRESS_FILE: &str = "address";

const TIMEOUT: Duration = Duration::from_secs(90);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(600);
/// Pages of the calendar list read, at most.
const MAX_PAGES: usize = 10;
/// Pages of events read per calendar and window before the read is given up as a failure: every page is followed,
/// since a search that stopped short would say an event is not there. A page holds up to 2500 events.
const MAX_EVENT_PAGES: usize = 200;

pub struct Google {
    name: String,
    command: String,
    dir: PathBuf,
    client: (String, String),
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_string()
}

/// Whether a sign-in's permissions include all of `SCOPES`.
fn covers(scopes: &[String]) -> bool {
    SCOPES.iter().all(|s| scopes.iter().any(|g| g == s))
}

fn nonblank(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// `start` / `end` of a Google event: `{dateTime}` or `{date}`.
pub fn parse_when(v: &Value) -> Option<Time> {
    if let Some(dt) = v["dateTime"].as_str() {
        return DateTime::parse_from_rfc3339(dt)
            .ok()
            .map(|t| Time::At(t.with_timezone(&Utc)));
    }
    v["date"]
        .as_str()
        .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
        .map(Time::Date)
}

pub fn when_json(t: &Time) -> Value {
    match t {
        Time::At(t) => json!({ "dateTime": t.to_rfc3339_opts(chrono::SecondsFormat::Secs, true) }),
        Time::Date(d) => json!({ "date": d.format("%Y-%m-%d").to_string() }),
    }
}

/// `when_json` for a patch: Google merges a patch's nested objects into the event's, so the
/// field of the other kind is cleared explicitly, or a move between all-day and timed keeps both
/// `date` and `dateTime` and is rejected.
fn patch_when_json(t: &Time) -> Value {
    let mut v = when_json(t);
    match t {
        Time::At(_) => v["date"] = Value::Null,
        Time::Date(_) => {
            v["dateTime"] = Value::Null;
            v["timeZone"] = Value::Null;
        }
    }
    v
}

/// cloud-calendar's own gws directory for an account, beside its config file.
pub fn gws_dir(name: &str) -> PathBuf {
    crate::config::config_dir().join("gws").join(name)
}

fn sign_in_url(line: &str) -> Option<String> {
    line.split_whitespace()
        .find(|w| w.starts_with("https://accounts.google.com/"))
        .map(str::to_string)
}

fn open_browser(url: &str) {
    let program = nonblank(std::env::var(BROWSER_ENV).ok()).unwrap_or_else(|| "xdg-open".into());
    let _ = Command::new(program)
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

impl Google {
    pub fn new(name: &str, _cfg: &AccountConfig) -> Self {
        let command = nonblank(std::env::var(COMMAND_ENV).ok()).unwrap_or_else(|| "gws".into());
        let env = |k| nonblank(std::env::var(k).ok());
        let client = env(CLIENT_ID_ENV)
            .zip(env(CLIENT_SECRET_ENV))
            .unwrap_or_else(|| (GOOGLE_CLIENT_ID.into(), GOOGLE_CLIENT_SECRET.into()));
        Self {
            name: name.into(),
            command,
            dir: gws_dir(name),
            client,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn signed_in(&self) -> bool {
        self.dir.join("credentials.enc").is_file()
    }

    fn fail(&self, kind: ErrorKind, message: impl AsRef<str>) -> Error {
        Error::new(kind, format!("Google: {}", message.as_ref()))
    }

    fn missing(&self) -> Error {
        self.fail(
            ErrorKind::AccountUnavailable,
            format!(
                "Google's Workspace CLI isn't installed (no `{}` on PATH); {INSTALL_HINT}",
                self.command
            ),
        )
    }

    fn gws(&self) -> Command {
        self.gws_in(&self.dir)
    }

    /// `gws` confined to a gws directory: this account's, or another Cloud app's to read its sign-in.
    fn gws_in(&self, dir: &Path) -> Command {
        let (id, secret) = &self.client;
        let mut cmd = Command::new(&self.command);
        // gws also reads a .env from its working directory.
        cmd.current_dir(if dir.is_dir() {
            dir.to_path_buf()
        } else {
            std::env::temp_dir()
        })
        .env("GOOGLE_WORKSPACE_CLI_CONFIG_DIR", dir)
        .env("GOOGLE_WORKSPACE_CLI_KEYRING_BACKEND", "file")
        .env(
            "GOOGLE_APPLICATION_CREDENTIALS",
            dir.join("no-application-default-credentials.json"),
        )
        .env_remove("GOOGLE_WORKSPACE_CLI_TOKEN")
        .env_remove("GOOGLE_WORKSPACE_CLI_CREDENTIALS_FILE")
        .env("GOOGLE_WORKSPACE_CLI_CLIENT_ID", id)
        .env("GOOGLE_WORKSPACE_CLI_CLIENT_SECRET", secret);
        cmd
    }

    /// The sign-in gws keeps in `dir`, as `gws auth status` reports it after asking Google: its
    /// address and the permissions it has. None when there is none or Google no longer takes it.
    fn sign_in_at(&self, dir: &Path) -> Option<(String, Vec<String>)> {
        if !dir.join("credentials.enc").is_file() || !dir.join(KEY_FILE).is_file() {
            return None;
        }
        let Run::Done { status, stdout, .. } = run_command(self.gws_in(dir).args(["auth", "status"]), None, TIMEOUT)
        else {
            return None;
        };
        let stdout = String::from_utf8_lossy(&stdout);
        let v: Value = serde_json::from_str(&stdout[stdout.find('{')?..]).ok()?;
        if !status.success() || v["token_valid"] != true {
            return None;
        }
        let scopes = v["scopes"].as_array()?.iter().map(text).collect();
        nonblank(Some(text(&v["user"]))).map(|user| (user.to_lowercase(), scopes))
    }

    /// Whether this account's own sign-in works and covers what Cloud Calendar uses.
    pub fn works(&self) -> bool {
        self.sign_in_at(&self.dir).is_some_and(|(_, scopes)| covers(&scopes))
    }

    /// The address kept beside the sign-in in `dir`.
    fn recorded(dir: &Path) -> Option<String> {
        nonblank(std::fs::read_to_string(dir.join(ADDRESS_FILE)).ok()).map(|a| a.to_lowercase())
    }

    /// The address the sign-in in `dir` is of: the one kept there, else what Google says.
    fn address_at(&self, dir: &Path) -> Option<String> {
        Self::recorded(dir).or_else(|| self.sign_in_at(dir).map(|(address, _)| address))
    }

    /// The Google address this account is signed in to, kept beside the sign-in once known.
    pub fn address(&self) -> Option<String> {
        if !self.signed_in() {
            return None;
        }
        let address = self.address_at(&self.dir)?;
        if Self::recorded(&self.dir).is_none() {
            let _ = crate::config::write_private(&self.dir.join(ADDRESS_FILE), address.as_bytes());
        }
        Some(address)
    }

    /// The other Google accounts linked here, by the address each is signed in to.
    pub fn others(&self) -> Vec<(String, String)> {
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(crate::config::config_dir().join("gws"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|dir| *dir != self.dir)
            .collect();
        dirs.sort();
        dirs.iter()
            .filter_map(|dir| {
                let name = dir.file_name()?.to_string_lossy().into_owned();
                self.address_at(dir).map(|address| (address, name))
            })
            .collect()
    }

    /// The other Cloud apps' Google sign-ins on this computer that work and cover `SCOPES`: each one's
    /// address, gws directory and app, in the apps' order and then by account name. None with a
    /// client of your own: only the built-in one is shared by the three apps.
    fn sibling_sign_ins(&self) -> Vec<(String, PathBuf, &'static str)> {
        let mut found = Vec::new();
        let config = crate::config::config_dir();
        let Some(root) = config.parent().filter(|_| self.client.0 == GOOGLE_CLIENT_ID) else {
            return found;
        };
        for (folder, app) in SIBLINGS {
            let mut dirs: Vec<PathBuf> = std::fs::read_dir(root.join(folder).join("gws"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();
            dirs.sort();
            for dir in dirs {
                if let Some((address, scopes)) = self.sign_in_at(&dir)
                    && covers(&scopes)
                {
                    found.push((address, dir, app));
                }
            }
        }
        found
    }

    /// `sibling_sign_ins` of the addresses no other account here is signed in to: what a new account
    /// could take over.
    fn takeable(&self) -> Vec<(String, PathBuf, &'static str)> {
        let mut found = self.sibling_sign_ins();
        if !found.is_empty() {
            let here = self.others();
            found.retain(|(address, ..)| !here.iter().any(|(linked, _)| linked == address));
        }
        found
    }

    /// The Google addresses a new account could take over from another Cloud app, each once, with
    /// the app whose sign-in `adopt` would take: for asking which one is meant when there are several.
    pub fn candidates(&self) -> Vec<(String, &'static str)> {
        let mut out: Vec<(String, &'static str)> = Vec::new();
        for (address, _, app) in self.takeable() {
            if !out.iter().any(|(listed, _)| *listed == address) {
                out.push((address, app));
            }
        }
        out
    }

    /// Takes over the Google sign-in another Cloud app has on this computer, in place of a browser
    /// sign-in: gws's two files are copied into this account's directory from the first sign-in
    /// there that works, covers `SCOPES` and is of the right address. For an account that was
    /// signed in, that is its own address; for a new one, any address no other account here is
    /// signed in to. (A sign-in from before addresses were kept is replaced only when one address
    /// could be meant.) `want` names the address a new account is for. Returns the address and the
    /// app's name. Only with the built-in client, which the three apps share.
    pub fn adopt(&self, want: Option<&str>) -> Option<(String, &'static str)> {
        let found = match Self::recorded(&self.dir) {
            Some(own) => {
                let mut found = self.sibling_sign_ins();
                found.retain(|(address, ..)| *address == own);
                found
            }
            None => {
                let mut found = self.takeable();
                if let Some(want) = want {
                    found.retain(|(address, ..)| address == want);
                }
                if self.signed_in() && found.iter().any(|(address, ..)| *address != found[0].0) {
                    return None;
                }
                found
            }
        };
        let (address, from, app) = found.first()?.clone();
        crate::config::private_dir(&self.dir).ok()?;
        // The key first: a sign-in that can't be read is "not signed in", never another's.
        let _ = std::fs::remove_file(self.dir.join("credentials.enc"));
        for file in [KEY_FILE, "credentials.enc"] {
            let tmp = self.dir.join(format!("{file}.adopting"));
            let copied = std::fs::copy(from.join(file), &tmp).and_then(|_| std::fs::rename(&tmp, self.dir.join(file)));
            if copied.is_err() {
                let _ = std::fs::remove_file(&tmp);
                let _ = std::fs::remove_file(self.dir.join("credentials.enc"));
                return None;
            }
        }
        // Access tokens gws cached for the sign-in that was here are not this one's.
        let _ = std::fs::remove_file(self.dir.join("token_cache.json"));
        let _ = crate::config::write_private(&self.dir.join(ADDRESS_FILE), address.as_bytes());
        Some((address, app))
    }

    /// Google's browser sign-in through `gws auth login`: gws prints a link, opened here in the
    /// browser, and waits for Google to send the browser back.
    pub fn login(&self) -> Result<()> {
        let mut cmd = self.gws();
        crate::config::private_dir(&self.dir).map_err(|e| {
            self.fail(
                ErrorKind::AccountUnavailable,
                format!("could not create {}: {e}", self.dir.display()),
            )
        })?;
        cmd.current_dir(&self.dir)
            .args(["auth", "login", "--scopes", SIGN_IN_SCOPES])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd.spawn().map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                self.missing()
            } else {
                self.fail(ErrorKind::AccountUnavailable, e.to_string())
            }
        })?;
        let opened = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let watch = |pipe: Box<dyn Read + Send>| {
            let opened = opened.clone();
            std::thread::spawn(move || {
                let mut all = String::new();
                for line in BufReader::new(pipe).lines().map_while(std::result::Result::ok) {
                    if let Some(url) = sign_in_url(&line) {
                        if !opened.swap(true, std::sync::atomic::Ordering::SeqCst) {
                            open_browser(&url);
                        }
                        eprintln!("{line}");
                    }
                    all.push_str(&line);
                    all.push('\n');
                }
                all
            })
        };
        let out = child.stdout.take().map(|p| watch(Box::new(p)));
        let err = child.stderr.take().map(|p| watch(Box::new(p)));
        let deadline = Instant::now() + LOGIN_TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
                Ok(None) => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(self.fail(
                        ErrorKind::AccountAuth,
                        "the Google sign-in wasn't finished within 10 minutes",
                    ));
                }
                Err(e) => return Err(self.fail(ErrorKind::AccountUnavailable, e.to_string())),
            }
        };
        let _ = out.and_then(|h| h.join().ok());
        let stderr = err.and_then(|h| h.join().ok()).unwrap_or_default();
        if !status.success() || !self.signed_in() {
            let last = stderr
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .to_string();
            return Err(self.fail(
                ErrorKind::AccountAuth,
                format!("the Google sign-in didn't finish ({status}) {last}"),
            ));
        }
        // Maybe another Google account now.
        let _ = std::fs::remove_file(self.dir.join(ADDRESS_FILE));
        Ok(())
    }

    /// Signs out on this computer: removes cloud-calendar's gws directory.
    pub fn forget(&self) -> std::io::Result<bool> {
        match std::fs::remove_dir_all(&self.dir) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// `gws calendar <resource> <method> --params <params> [--json <body>]`.
    fn call(&self, resource: &str, method: &str, params: Value, body: Option<&Value>) -> Result<Value> {
        if !self.signed_in() {
            return Err(self.fail(
                ErrorKind::AccountAuth,
                format!("not signed in; run `cloud-calendar account login {}`", self.name),
            ));
        }
        let what = format!("{resource} {method}");
        let mut cmd = self.gws();
        cmd.args(["calendar", resource, method])
            .arg("--params")
            .arg(params.to_string());
        if let Some(b) = body {
            cmd.arg("--json").arg(b.to_string());
        }
        let (status, stdout, stderr) = match run_command(&mut cmd, None, TIMEOUT) {
            Run::Done { status, stdout, stderr } => (status, stdout, stderr),
            Run::Missing => return Err(self.missing()),
            Run::TimedOut => {
                return Err(self.fail(
                    ErrorKind::AccountUnavailable,
                    format!("`gws calendar {what}` took longer than {}s", TIMEOUT.as_secs()),
                ));
            }
            Run::Failed(e) => {
                return Err(self.fail(
                    ErrorKind::AccountUnavailable,
                    format!("could not run {}: {e}", self.command),
                ));
            }
        };
        let parsed: std::result::Result<Value, _> = serde_json::from_slice(&stdout);
        if status.success() {
            if String::from_utf8_lossy(&stdout).trim().is_empty() {
                return Ok(Value::Null);
            }
            return parsed.map_err(|e| {
                self.fail(
                    ErrorKind::AccountUnavailable,
                    format!("`gws calendar {what}` answered something that isn't JSON ({e})"),
                )
            });
        }
        Err(self.gws_error(status.code(), &parsed.unwrap_or(Value::Null), &stderr, &what))
    }

    /// gws's exit statuses: 1 API error (Google's HTTP status in the JSON), 2 auth, 3 validation,
    /// 4 discovery (Google unreachable), 5 other; the error JSON goes to stdout.
    fn gws_error(&self, code: Option<i32>, out: &Value, stderr: &str, what: &str) -> Error {
        let err = &out["error"];
        let mut message = text(&err["message"]);
        if message.is_empty() {
            message = stderr
                .lines()
                .rev()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("")
                .trim()
                .to_string();
        }
        if message.is_empty() {
            message = format!("`gws calendar {what}` failed");
        }
        let message: String = message.lines().next().unwrap_or("").chars().take(300).collect();
        let again = format!("run `cloud-calendar account login {}` to sign in again", self.name);
        match (code, err["code"].as_i64().unwrap_or(0)) {
            (Some(2), _) | (Some(1), 401) => self.fail(
                ErrorKind::AccountAuth,
                format!("the Google sign-in expired or was revoked ({message}); {again}"),
            ),
            (Some(1), 403) if message.to_ascii_lowercase().contains("insufficient") => {
                self.fail(ErrorKind::AccountAuth, format!("not allowed ({message}); {again}"))
            }
            (Some(1), 403) => self.fail(ErrorKind::BadRequest, message),
            (Some(1), 404 | 410) => self.fail(ErrorKind::NotFound, message),
            (Some(1), 400) => self.fail(ErrorKind::BadRequest, message),
            (Some(1), 429) => self.fail(
                ErrorKind::AccountUnavailable,
                format!("Google is rate limiting ({message}); try again shortly"),
            ),
            (Some(4), _) => self.fail(
                ErrorKind::AccountUnavailable,
                format!("couldn't reach Google ({message})"),
            ),
            (Some(3), _) => self.fail(
                ErrorKind::AccountUnavailable,
                format!("gws rejected `{what}` ({message}); is gws up to date?"),
            ),
            _ => self.fail(ErrorKind::AccountUnavailable, message),
        }
    }

    /// Every entry of the calendar list.
    fn calendar_list(&self) -> Result<Vec<Value>> {
        let mut items = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..MAX_PAGES {
            let mut params = json!({ "maxResults": 250 });
            if let Some(t) = &token {
                params["pageToken"] = json!(t);
            }
            let page = self.call("calendarList", "list", params, None)?;
            items.extend(page["items"].as_array().cloned().unwrap_or_default());
            token = nonblank(page["nextPageToken"].as_str().map(str::to_string));
            if token.is_none() {
                break;
            }
        }
        Ok(items)
    }

    fn to_calendar(&self, c: &Value) -> Option<Calendar> {
        let id = text(&c["id"]);
        if id.is_empty() {
            return None;
        }
        let name = nonblank(c["summaryOverride"].as_str().map(str::to_string)).unwrap_or_else(|| text(&c["summary"]));
        Some(Calendar {
            id: format!("{}:{id}", self.name),
            account: self.name.clone(),
            name: if name.is_empty() { id.clone() } else { name },
            color: nonblank(c["backgroundColor"].as_str().map(str::to_string)),
            writable: matches!(c["accessRole"].as_str(), Some("owner" | "writer")),
            hidden: c["selected"] != json!(true),
        })
    }

    /// A Google event of calendar `cal` as cloud-calendar's, or None for one that was cancelled or has no times. Its
    /// ID is `id` when given (the one it was asked for by), else the one a listing gives it.
    fn to_event(&self, cal: &Calendar, e: &Value, id: Option<&str>) -> Option<Event> {
        if e["status"] == "cancelled" {
            return None;
        }
        let (start, end) = (parse_when(&e["start"])?, parse_when(&e["end"])?);
        let recurring = e["recurringEventId"].as_str().is_some_and(|r| !r.is_empty())
            || e["recurrence"].as_array().is_some_and(|rules| !rules.is_empty());
        let id = match id {
            Some(id) => id.to_string(),
            None => {
                let suffix = if recurring {
                    provider::occurrence_suffix(&start)
                } else {
                    String::new()
                };
                format!("{}/{}{suffix}", cal.id, text(&e["id"]))
            }
        };
        let title = text(&e["summary"]);
        Some(Event {
            id,
            account: self.name.clone(),
            calendar_id: cal.id.clone(),
            calendar: cal.name.clone(),
            color: cal.color.clone(),
            title: if title.is_empty() { "(no title)".into() } else { title },
            all_day: start.is_date(),
            start,
            end,
            location: nonblank(e["location"].as_str().map(str::to_string)),
            notes: nonblank(e["description"].as_str().map(str::to_string)),
            recurring,
        })
    }

    /// A calendar's events overlapping the range, repeating ones as their occurrences, from every page of them.
    fn calendar_events(&self, cal: &Calendar, range: &Range) -> Result<Vec<Event>> {
        let cal_id = provider::local_id(&self.name, "Google", &cal.id)?;
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..MAX_EVENT_PAGES {
            let mut params = json!({
                "calendarId": cal_id,
                "timeMin": range.start.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                "timeMax": range.end.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
                "singleEvents": true,
                "orderBy": "startTime",
                "maxResults": 2500,
            });
            if let Some(t) = &token {
                params["pageToken"] = json!(t);
            }
            let page = self.call("events", "list", params, None)?;
            out.extend(
                page["items"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|e| self.to_event(cal, e, None))
                    .filter(|e| range.overlaps(&e.start, &e.end)),
            );
            token = nonblank(page["nextPageToken"].as_str().map(str::to_string));
            if token.is_none() {
                return Ok(out);
            }
        }
        Err(self.fail(
            ErrorKind::AccountUnavailable,
            format!(
                "calendar \"{}\" has more events in this window than are read ({MAX_EVENT_PAGES} pages): narrow the window",
                cal.name
            ),
        ))
    }

    /// The events of every calendar shown in Google Calendar, over the range (see `calendar_events`).
    fn shown_events(&self, range: &Range) -> Result<Vec<Event>> {
        let list = self.calendar_list()?;
        let cals: Vec<Calendar> = list
            .iter()
            .filter(|c| c["selected"] == json!(true))
            .filter_map(|c| self.to_calendar(c))
            .collect();
        let results = crate::concurrency::map(&cals, |c| self.calendar_events(c, range));
        let mut out = Vec::new();
        for r in results {
            out.extend(r.unwrap_or_else(|_| Err(self.fail(ErrorKind::AccountUnavailable, "failed unexpectedly")))?);
        }
        Ok(out)
    }

    /// `(calendarId, eventId, is an occurrence)` from an event ID.
    fn event_ref<'a>(&self, id: &'a str) -> Result<(&'a str, &'a str, bool)> {
        let local = provider::local_id(&self.name, "Google", id)?;
        let (base, occurrence) = provider::split_occurrence(local);
        let (cal, ev) = base
            .rsplit_once('/')
            .filter(|(c, e)| !c.is_empty() && !e.is_empty())
            .ok_or_else(|| self.fail(ErrorKind::NotFound, format!("{id} isn't a Google event ID")))?;
        Ok((cal, ev, occurrence.is_some()))
    }

    /// The event an action reaches: an occurrence's series, else the event itself; with it, the
    /// event as Google has it.
    fn target(&self, id: &str) -> Result<(String, String, Value)> {
        let (cal, ev, occurrence) = self.event_ref(id)?;
        let current = self.call("events", "get", json!({ "calendarId": cal, "eventId": ev }), None)?;
        let series = text(&current["recurringEventId"]);
        if occurrence && !series.is_empty() {
            return Ok((cal.to_string(), series, current));
        }
        Ok((cal.to_string(), ev.to_string(), current))
    }
}

impl Provider for Google {
    fn name(&self) -> &str {
        &self.name
    }

    fn label(&self) -> &str {
        "Google"
    }

    fn status(&self) -> AccountStatus {
        let mut s = AccountStatus {
            name: self.name.clone(),
            provider: "google".into(),
            label: "Google".into(),
            ..Default::default()
        };
        if !self.signed_in() {
            s.detail = format!("not signed in: run `cloud-calendar account login {}`", self.name);
            return s;
        }
        match self.calendar_list() {
            Ok(c) => {
                s.ok = true;
                s.detail = match Self::recorded(&self.dir) {
                    Some(address) => format!("{address}, signed in via {} ({} calendars)", self.command, c.len()),
                    None => format!("signed in via {} ({} calendars)", self.command, c.len()),
                };
            }
            Err(e) => s.detail = e.message,
        }
        s
    }

    fn sign_in(&self) -> Result<()> {
        self.login()
    }

    fn calendars(&self) -> Result<Vec<Calendar>> {
        Ok(self
            .calendar_list()?
            .iter()
            .filter_map(|c| self.to_calendar(c))
            .collect())
    }

    fn events(&self, range: &Range) -> Result<Vec<Event>> {
        self.shown_events(range)
    }

    fn is_event_id(&self, id: &str) -> bool {
        self.event_ref(id).is_ok()
    }

    fn event(&self, id: &str) -> Result<EventDetail> {
        let (cal_id, ev, _) = self.event_ref(id)?;
        let e = self.call("events", "get", json!({ "calendarId": cal_id, "eventId": ev }), None)?;
        // Its calendar's name and colour, and the reminders the calendar gives an event that has none of its own.
        let entry = self
            .calendar_list()?
            .into_iter()
            .find(|c| c["id"].as_str() == Some(cal_id));
        let cal = entry
            .as_ref()
            .and_then(|c| self.to_calendar(c))
            .unwrap_or_else(|| Calendar {
                id: format!("{}:{cal_id}", self.name),
                account: self.name.clone(),
                name: cal_id.to_string(),
                color: None,
                writable: false,
                hidden: false,
            });
        let event = self
            .to_event(&cal, &e, Some(id))
            .ok_or_else(|| self.fail(ErrorKind::NotFound, format!("no such event {id} (deleted?)")))?;
        // An occurrence carries no rule: its series does.
        let series = text(&e["recurringEventId"]);
        let rules = if e["recurrence"].is_array() || series.is_empty() {
            e["recurrence"].clone()
        } else {
            self.call(
                "events",
                "get",
                json!({ "calendarId": cal_id, "eventId": series }),
                None,
            )
            .map(|master| master["recurrence"].clone())
            .unwrap_or(Value::Null)
        };
        let repeat = rules
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|rule| rule.trim().trim_start_matches("RRULE:").to_string())
            .filter(|rule| !rule.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let attendees = e["attendees"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|a| Attendee {
                name: nonblank(a["displayName"].as_str().map(str::to_string)),
                email: nonblank(a["email"].as_str().map(str::to_string)),
                answer: answer(a["responseStatus"].as_str().unwrap_or_default()),
                organizer: a["organizer"] == json!(true),
            })
            .collect();
        let reminders = if e["reminders"]["useDefault"] == json!(true) {
            // The calendar's own apply to timed events alone.
            entry
                .as_ref()
                .filter(|_| !event.all_day)
                .map(|c| c["defaultReminders"].clone())
                .unwrap_or(Value::Null)
        } else {
            e["reminders"]["overrides"].clone()
        };
        let alarms = reminders
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| {
                Some(Alarm {
                    minutes_before: r["minutes"].as_i64()?,
                    how: nonblank(r["method"].as_str().map(str::to_string)),
                })
            })
            .collect();
        Ok(EventDetail {
            event,
            repeat: nonblank(Some(repeat)),
            attendees,
            alarms,
            link: nonblank(e["htmlLink"].as_str().map(str::to_string)),
            meeting_link: nonblank(e["hangoutLink"].as_str().map(str::to_string)),
        })
    }

    fn create(&self, event: &NewEvent) -> Result<String> {
        check_span(&event.start, &event.end)?;
        let cal = provider::local_id(&self.name, "Google", &event.calendar_id)?;
        let mut body =
            json!({ "summary": event.title, "start": when_json(&event.start), "end": when_json(&event.end) });
        if let Some(l) = event.location.as_deref().filter(|l| !l.trim().is_empty()) {
            body["location"] = json!(l);
        }
        if let Some(n) = event.notes.as_deref().filter(|n| !n.trim().is_empty()) {
            body["description"] = json!(n);
        }
        let created = self.call("events", "insert", json!({ "calendarId": cal }), Some(&body))?;
        let id = text(&created["id"]);
        if id.is_empty() {
            return Err(self.fail(
                ErrorKind::AccountUnavailable,
                "unexpected answer to `gws calendar events insert` (no id)",
            ));
        }
        Ok(format!("{}:{cal}/{id}", self.name))
    }

    fn update(&self, id: &str, change: &EventChange) -> Result<String> {
        let (_, _, occurrence) = self.event_ref(id)?;
        if occurrence {
            provider::refuse_series_move("Google", change)?;
        }
        let (cal, target, current) = self.target(id)?;
        let mut body = Map::new();
        if let Some(t) = &change.title {
            body.insert("summary".into(), json!(t));
        }
        if let Some(l) = &change.location {
            body.insert("location".into(), json!(l.trim()));
        }
        if let Some(n) = &change.notes {
            body.insert("description".into(), json!(n.trim()));
        }
        if change.moves() {
            let (Some(s), Some(e)) = (parse_when(&current["start"]), parse_when(&current["end"])) else {
                return Err(self.fail(ErrorKind::AccountUnavailable, "the event has no start or end to move"));
            };
            let (s, e) = provider::changed_span(change, s, e)?;
            body.insert("start".into(), patch_when_json(&s));
            body.insert("end".into(), patch_when_json(&e));
        }
        if body.is_empty() {
            return Ok(id.to_string());
        }
        self.call(
            "events",
            "patch",
            json!({ "calendarId": cal, "eventId": target }),
            Some(&Value::Object(body)),
        )
        .map(|_| id.to_string())
    }

    fn delete(&self, id: &str) -> Result<()> {
        let (cal, ev, occurrence) = self.event_ref(id)?;
        let target = if occurrence { self.target(id)?.1 } else { ev.to_string() };
        self.call(
            "events",
            "delete",
            json!({ "calendarId": cal, "eventId": target }),
            None,
        )
        .map(|_| ())
    }
}
