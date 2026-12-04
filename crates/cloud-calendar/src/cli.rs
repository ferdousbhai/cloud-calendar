use clap::{Args, Parser, Subcommand};

#[derive(Parser, Debug)]
#[command(
    name = "cloud-calendar",
    version,
    about = "Your iCloud, Google and HEY calendars in one place, from the terminal",
    long_about = "cloud-calendar reads and changes events across linked calendar accounts: iCloud (through icloud-session), Google (through `gws`) and HEY (through `hey`).\n\
                  Output is human-readable on a terminal and a JSON envelope {ok, data, summary, meta} when piped.\n\
                  Exits 0 on success and 1 on any failure; errors go to stderr, as {ok: false, error: {code, message}} unless output is text. The code says what failed: usage, bad_request, not_configured, account_unauthorized, keyring_unavailable, not_found, account_unavailable.",
    disable_help_subcommand = true
)]
pub struct Cli {
    #[command(flatten)]
    pub global: GlobalArgs,

    #[command(subcommand)]
    pub command: Option<Command>,
}

#[derive(Args, Debug, Clone, Default)]
pub struct GlobalArgs {
    /// Output the JSON envelope {ok, data, summary, meta} (default when piped)
    #[arg(long, global = true)]
    pub json: bool,
    /// Output only the result data as JSON, without the envelope
    #[arg(long, global = true)]
    pub quiet: bool,
    /// Output only IDs, one per line
    #[arg(long, global = true)]
    pub ids_only: bool,
    /// Output only the number of results
    #[arg(long, global = true)]
    pub count: bool,
    /// Force human-readable output even when piped
    #[arg(long, global = true)]
    pub styled: bool,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Open the desktop app's window (or bring it to the front), at one event when given its ID
    #[command(
        long_about = "Opens the desktop app's window, or brings the open one to the front. With an event's ID, as the listings print it (`<account>:<id>`, an occurrence of a repeating event included), the window moves to the event's week and opens the event. Anything that is not an event's ID of a linked account is a usage error, and opens nothing.",
        after_help = "EXAMPLES:\n  cloud-calendar open\n  cloud-calendar open icloud:home/1F2E3D4C-0000-4000-8000-000000000000\n  cloud-calendar open \"$(cloud-calendar search dentist --limit 1 --ids-only)\""
    )]
    Open {
        /// The event to show: its ID, as `search`, `agenda`, `today` and `week` print it
        id: Option<String>,
    },
    /// Show the config file and whether each account is signed in and reachable
    Status,
    /// Link, sign in to and unlink calendar accounts
    #[command(subcommand)]
    Account(AccountCommand),
    /// List the calendars of every account
    Calendars,
    /// Events from a day on, every account merged (default: today and the next 6 days)
    Agenda(AgendaArgs),
    /// Today's events
    Today,
    /// The events of the week (Monday to Sunday) a day falls in
    Week {
        /// Any day of the week (YYYY-MM-DD, today, tomorrow, +N); default today
        date: Option<String>,
    },
    /// Find events by the words in their title, location or notes, across every account
    #[command(
        long_about = "Finds events across every linked account: every word given must be in the event's title, location or notes, whatever its case (no words: every event). It looks from one year back to one year ahead unless --since or --before says otherwise, and shows what is still ahead first, the soonest first, then the past, the latest first. Google is asked through its own search, which matches whole words (`dent` does not find \"Dentist\" there); iCloud and HEY have none, so their events of the window are read and matched here. An account that could not be searched is named in the summary and is a warning.",
        after_help = "EXAMPLES:\n  cloud-calendar search dentist\n  cloud-calendar search lunch sam --since 2026-01-01 --before 2026-07-01\n  cloud-calendar search --calendar Work --account google --since today --limit 50\n  cloud-calendar search standup --ids-only"
    )]
    Search(SearchArgs),
    /// Show one event in full, or add, change or delete one
    #[command(subcommand)]
    Event(EventCommand),
    /// Print the agent skill (SKILL.md) built into cloud-calendar, or install it for your coding agents
    Skill {
        #[command(subcommand)]
        command: Option<SkillCommand>,
    },
    /// Send notifications for events starting soon (run every minute by cloud-calendar-notify.timer)
    Notify {
        /// Read the accounts now instead of the cached next day
        #[arg(long)]
        refresh: bool,
    },
    /// Print one JSON object a line as each event reaches a lead time of notify_minutes, until stopped
    #[command(
        long_about = "Stays running and prints one JSON object a line (JSONL, no envelope) for each timed event as it reaches a lead time of notify_minutes: the moment `notify` would show a notification, for a program that reads a pipe. Fields: source (\"calendar\"), id, at (Unix ms, when the lead was reached), from (the calendar), title, text, event, start, end, location, minutes_before. It shows no notification and needs no timer. All-day events are not printed, and neither is an event that has started."
    )]
    Watch {
        /// Also print leads reached since this time, in Unix milliseconds, for events that have not started (a day back at most)
        #[arg(long, value_name = "UNIX_MS")]
        since: Option<i64>,
        /// Seconds between looks
        #[arg(long, default_value_t = 60, value_name = "SECONDS")]
        interval: u64,
        /// Stop after this many looks (for scripts and tests)
        #[arg(long, value_name = "N")]
        max_polls: Option<u64>,
    },
}

#[derive(Subcommand, Debug)]
pub enum SkillCommand {
    /// Copy SKILL.md to ~/.agents/skills/cloud-calendar/ and link it into ~/.claude/skills/ when Claude Code is installed
    Install,
    /// Remove the skill and link that `skill install` created
    Remove,
}

#[derive(Subcommand, Debug)]
pub enum AccountCommand {
    /// List linked accounts and whether they work
    List,
    /// Link an account and sign in: icloud, google or hey
    Add(AddArgs),
    /// Sign in to a linked account again
    Login { name: String },
    /// Unlink an account and forget what Cloud Calendar kept for it
    Remove {
        name: String,
        /// Confirm
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Args, Debug)]
pub struct AddArgs {
    /// icloud (icloud-session's sign-in), google or hey
    pub provider: String,
    /// The account's name, which prefixes its IDs (default: the provider)
    #[arg(long)]
    pub name: Option<String>,
    /// Google: the address the account is for, when Cloudmail or Cloud Contacts is signed in to several
    #[arg(long)]
    pub address: Option<String>,
    /// HEY: the hey CLI's linked-account selector
    #[arg(long)]
    pub hey_account: Option<String>,
}

#[derive(Args, Debug)]
pub struct AgendaArgs {
    /// First day (YYYY-MM-DD, today, tomorrow, +N)
    #[arg(long, default_value = "today")]
    pub from: String,
    /// How many days, 1 to 366
    #[arg(long, default_value_t = 7)]
    pub days: u32,
}

#[derive(Args, Debug)]
pub struct SearchArgs {
    /// Words that must all be in the title, the location or the notes
    pub words: Vec<String>,
    /// Only this calendar: its ID or its name (see `cloud-calendar calendars`)
    #[arg(long)]
    pub calendar: Option<String>,
    /// Only this account (see `cloud-calendar account list`)
    #[arg(long)]
    pub account: Option<String>,
    /// First day looked at (YYYY-MM-DD, today, tomorrow, +N, -N); default one year back
    #[arg(long, allow_hyphen_values = true)]
    pub since: Option<String>,
    /// The day after the last one looked at, in the same form; default one year ahead
    #[arg(long, allow_hyphen_values = true)]
    pub before: Option<String>,
    /// How many events to show at most, 1 to 500
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
}

#[derive(Subcommand, Debug)]
pub enum EventCommand {
    /// Show one event in full: its calendar, times, repeat rule, location, notes, attendees and their answers, alarms and link
    #[command(
        long_about = "Shows one event in full, by the ID a listing printed for it (`search`, `agenda`, `today`, `week`): its title, calendar, start and end, whether it is all-day, how it repeats, its location and notes, who was invited and what they answered, its alarms and its link. The ID of one occurrence of a repeating event shows that occurrence's own times, with the series' rule.",
        after_help = "EXAMPLES:\n  cloud-calendar event show icloud:home/1F2E3D4C-0000-4000-8000-000000000000\n  cloud-calendar event show \"$(cloud-calendar search dentist --limit 1 --ids-only)\" --json"
    )]
    Show {
        /// The event's ID, as the listings print it
        id: String,
    },
    /// Add an event. A date alone (2026-10-09) makes it all-day; a time (2026-10-09 14:00) makes it timed.
    Add(EventAddArgs),
    /// Change an event; only the options given change. An occurrence of a repeating Google event changes the whole series (not its time); repeating iCloud and HEY events can't be changed here.
    Edit(EventEditArgs),
    /// Delete an event. An occurrence of a repeating Google or HEY event deletes the whole series; repeating iCloud events can't be deleted here.
    Delete {
        id: String,
        /// Confirm
        #[arg(long)]
        yes: bool,
    },
}

#[derive(Args, Debug)]
pub struct EventAddArgs {
    /// Calendar ID (see `cloud-calendar calendars`)
    #[arg(long)]
    pub calendar: String,
    #[arg(long)]
    pub title: String,
    /// Start: 2026-10-09 14:00, tomorrow 09:30, 14:00 (today), or a date for all-day
    #[arg(long)]
    pub start: String,
    /// End, in the same form (default: an hour later, or one day for all-day)
    #[arg(long, conflicts_with = "length")]
    pub end: Option<String>,
    /// Length instead of an end: 30m, 1h30m, 2d
    #[arg(long)]
    pub length: Option<String>,
    #[arg(long)]
    pub location: Option<String>,
    #[arg(long)]
    pub notes: Option<String>,
}

#[derive(Args, Debug)]
pub struct EventEditArgs {
    pub id: String,
    #[arg(long)]
    pub title: Option<String>,
    /// New start (keeps the length unless --end is given)
    #[arg(long)]
    pub start: Option<String>,
    #[arg(long)]
    pub end: Option<String>,
    /// New location ("" clears it)
    #[arg(long)]
    pub location: Option<String>,
    /// New notes ("" clears them)
    #[arg(long)]
    pub notes: Option<String>,
}
