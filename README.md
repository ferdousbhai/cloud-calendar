# Cloud Calendar

Your iCloud, Google and HEY calendars in one place on Omarchy: a fast native GTK app themed from
Omarchy, a CLI that people and AI agents can both drive, and event notifications through Omarchy's
own notification system. It is the calendar sibling of [cloud-mail](https://github.com/ferdousbhai/cloud-mail).

![The week view: seven columns of events from two accounts, each with its calendar's colour](docs/screenshot.png)

- **One merged view.** Every linked account's events in one week or agenda, each tagged with its
  account and calendar. If one account is signed out or offline, the others still load, and one line
  says what's wrong.
- **Read and write.** Add, change and delete events in any calendar you can write to.
- **No separate iCloud sign-in.** iCloud uses the sign-in [icloud-session](https://github.com/ferdousbhai/icloud-for-omarchy)
  already keeps for your other iCloud apps.
- **No passwords of its own.** Every sign-in belongs to icloud-session, `gws` or `hey`; see
  [Where sign-ins live](#where-sign-ins-live).
- **Notifications** a few minutes before each timed event, through `omarchy-notification-send`;
  clicking one opens the app.

| Path | What |
|---|---|
| `crates/cloud-calendar-api` | Providers (`icloud.rs`, `google.rs`, `hey.rs`), the merged view (`unified.rs`), accounts (`accounts.rs`), notifications (`notify.rs`), config |
| `crates/cloud-calendar` | `cloud-calendar` CLI |
| `crates/cloud-calendar-gtk` | The desktop app (GTK4), opened by `cloud-calendar open` |
| `packaging/` | PKGBUILD (x86_64 and aarch64) and the notification timer's systemd user units |
| `manifest.json`, `plugin/` | The [bar widget](#bar-widget) for Omarchy's shell, installed apart from the package with `omarchy plugin add` |

## Install

Coming from a Mac? <https://ferdousbhai.com/icloud> installs this together with the other iCloud apps (Mail, Calendar, Contacts, Reminders, Notes, Photos and Find My) and signs you in to iCloud once for all of them.

To install only this app:

On Omarchy or Arch Linux (x86_64 and aarch64), from the signed package repository once a release
is published:

```sh
sudo bash -c 'f=$(mktemp) && trap "rm -f $f" EXIT &&
  curl -fsSLo "$f" https://github.com/ferdousbhai/cloud-calendar/releases/download/v0.4.1/install.sh &&
  echo "43bb2bff4b90c9864dd82669c071956b02221846888b4e93c23a2d0527151a01  $f" | sha256sum -c && bash "$f"'
systemctl --user enable --now cloud-calendar-notify.timer   # event notifications
```

Root downloads the installer to a file of its own, checks it is the file this page was written for
(its SHA-256), and runs that same file, so nothing unchecked runs as root, and nothing can change it
in between. The installer trusts the package-signing key (pinned by
fingerprint, the same key cloud-mail,
icloud-for-omarchy, ghost and omacloud use), adds the `[cloud-calendar]` repository (`[cloud-calendar-aarch64]` on ARM)
and installs the package, bringing one that is already installed up to the repository's version; it also installs
the [agent skill](#for-agents) for your coding agents (`cloud-calendar skill remove` takes it out). Updates then
arrive with `omarchy update`. Before the first release,
`cargo build --release` in a checkout builds `target/release/cloud-calendar` and the window it opens,
`target/release/cloud-calendar-gtk`. iCloud calendars need icloud-session (from
icloud-for-omarchy) installed; adding iCloud without it says so.

## Link your calendars

In the app, open **Accounts** and choose iCloud, Google or HEY; sign in again or remove an account
there too. From a terminal, `cloud-calendar account add icloud|google|hey` does the same.

Each account gets a short name (its provider's, unless you pick another with `--name`), which
starts the IDs of its calendars and events: `icloud:…`, `google:…`, `hey:…`.

### iCloud

```sh
cloud-calendar account add icloud
```

iCloud calendars come from icloud.com's own calendar service, signed in through icloud-session.
If you're already signed in to iCloud for Notes, Photos or Find My, linking is instant; if not,
icloud-session opens its iCloud sign-in window. Removing the account leaves icloud-session signed in,
since your other apps share it. There is one iCloud account: the one icloud-session holds.

Repeating iCloud events are shown but can't be changed or deleted here yet: how icloud.com changes a
whole series isn't established well enough to rely on. Use the Calendar app or icloud.com for those.

### Google

Google Calendar goes through Google's own [Workspace CLI `gws`](https://github.com/googleworkspace/cli),
the way cloud-mail reaches Gmail, with one browser sign-in and no Google Cloud setup of your own:
Cloud Calendar brings its own Google sign-in.

```sh
npm install -g @googleworkspace/cli
cloud-calendar account add google      # opens Google's sign-in in your browser, once
```

One sign-in serves [Cloudmail](https://github.com/ferdousbhai/cloud-mail), Cloud Calendar and
[Cloud Contacts](https://github.com/ferdousbhai/cloud-contacts). When one of the other two is
already signed in to Google on this computer, `account add google` uses that sign-in and opens no
browser, and says which address it took. Otherwise the browser sign-in asks for what the three
apps use (your mail and its filters, your events and calendar list, your contacts), so the other
two won't ask again; Cloud Calendar itself reads and writes events and reads your calendar list,
nothing else. To use another Google account than the one it took, run
`cloud-calendar account login google`: an account that is signed in always gets the browser.

Several Google accounts work side by side, each under a name of its own:

```sh
cloud-calendar account add google --name work   # its IDs start with work:
```

In the window, the Google button under Accounts links one more each time (`google`, `google-2`, …),
and asks which address it is for when the other apps are signed in to several: one of theirs, or
"Another account…" for one you sign in to in the browser.
A new account takes over the sign-in of an address Cloudmail or Cloud Contacts has and Cloud
Calendar doesn't yet, one address at a time; with none left, the browser opens for you to choose
the account. `--address you@example.com` says which address a new account is for. The same
address can't be linked twice. `cloud-calendar account list` shows which address each account is.

Calendars you've hidden in Google Calendar stay hidden here. `gws` keeps the sign-in in Cloud
Calendar's own directory (`~/.config/cloud-calendar/gws/<name>`), apart from any `gws` you use
yourself. A sign-in taken from another Cloud app is a copy kept there too, so removing the account
in one app leaves the others signed in.

### HEY

HEY Calendar goes through HEY's official [`hey` CLI](https://github.com/basecamp/hey-cli) (1.7 or
newer), which signs in with one browser login and keeps the sign-in in your keyring.

```sh
cloud-calendar account add hey
```

HEY reads by week, over the calendars switched on in HEY. Moving a HEY event needs both its new
start and its new end, because the CLI can't read one event back to keep its length. Events can't
be added to HEY's personal calendar (HEY refuses them there), so it shows as read-only.

Editing a HEY event, even just its title, removes its countdown, flattens its notes' formatting and
detaches an attached email you can't read: HEY's CLI resends the whole event, and HEY serves notes
back as plain text and countdowns and such emails not at all. The editor says so before you save, and `cloud-calendar event edit` adds an
`edit_side_effects` warning to its output.

### Where sign-ins live

| Account | Sign-in | Kept in |
|---|---|---|
| iCloud | icloud-session's | icloud-session's keyring items |
| Google | `gws`'s | `~/.config/cloud-calendar/gws/<name>/credentials.enc`, encrypted with a key in a file beside it: gws can't keep that key only in the keyring on Linux |
| HEY | `hey`'s | the keyring; linking refuses a `hey` that fell back to its plain file |

### Accounts

```sh
cloud-calendar account list            # which accounts are linked and working
cloud-calendar account login icloud    # sign in again
cloud-calendar account remove google --yes
```

## Use it

Open **Cloud Calendar** from the app launcher, or run `cloud-calendar open`. `cloud-calendar open <event id>` opens it
at one event: the window (the one already open, if there is one) moves to the event's week and opens the event. Click an event to change or delete it, or a day's
heading to add an event on that day. A deleted event can be brought back with **Undo** for a few
seconds; closing the editor with changes that were not saved asks first.

| Key | Does |
|---|---|
| `h` or `←` | The week before (two weeks in the agenda) |
| `l` or `→` | The week after |
| `t` | Today |
| `a` | Switch between the week and the two-week agenda |
| `n` | New event |
| `r` | Reload |
| `?` or `F1` | Show or hide every shortcut (`F1` or `Ctrl+?` in the editor and Accounts) |
| `Tab`, `Shift+Tab` | Move between the buttons, the search and the events |
| `Enter` or `Space` | Open the event, or press the button, that has the keyboard |
| `Escape` | Close the editor or Accounts |
| `Ctrl+W` | Close the window |
| `Ctrl+Q` | Quit |

The single letters, `?` and the arrows act in the main window only, and not while you are typing in the
search. In a language that reads right to left, `←` is the week after and `→` the week before, as the week runs. `Escape`, `Ctrl+W` and `Ctrl+Q` ask before they discard an event's unsaved changes, and a
save or delete that is under way finishes after the last window has closed.

To open it with `SUPER + SHIFT + C`, which Omarchy binds to HEY's web calendar by default, add this
to `~/.config/hypr/bindings.lua`:

```lua
hl.unbind("SUPER + SHIFT + C")
o.bind("SUPER + SHIFT + C", "Calendar", "cloud-calendar open")
```

The app follows Omarchy's language (Setup > Region > Language), live, in its window and in its notifications, and
shows the window's times on that language's 12- or 24-hour clock; only English ships so far. The command line's output stays English.

### One name

The app is `cloud-calendar` everywhere: the command, the package, the `.desktop` file, the icon and the window's class
in Hyprland. Earlier versions ran the window as `cloud-calendar-gtk`, with the class `com.ferdousbhai.CloudCalendar`. What still
runs `cloud-calendar-gtk` (a key binding, a notification from before the upgrade) opens the window as before; a
Hyprland window rule that matched `class:com.ferdousbhai.CloudCalendar` needs `cloud-calendar` instead.

From the terminal:

```sh
cloud-calendar today
cloud-calendar week                    # this week, Monday to Sunday; or `week 2026-10-20`
cloud-calendar agenda --from tomorrow --days 14   # 1 to 366 days
cloud-calendar calendars               # calendar IDs, and which are read-only
cloud-calendar search dentist          # every account, a year back to a year ahead; what is ahead first
cloud-calendar search lunch sam --since 2026-01-01 --before 2026-07-01 --calendar Work --limit 50
cloud-calendar event show <id>         # one event in full: repeat rule, attendees and answers, alarms, link
cloud-calendar open <id>               # the same event in the window

cloud-calendar event add --calendar icloud:home --title "Dentist" \
  --start "2026-10-14 09:00" --length 45m --location "Main St"
cloud-calendar event add --calendar hey:11 --title "Away" --start 2026-10-20 --end 2026-10-23   # all-day, 20th to 22nd
cloud-calendar event edit <id> --start "tomorrow 15:00"      # keeps the length
cloud-calendar event edit <id> --location ""                 # clears it
cloud-calendar event delete <id> --yes
```

A date alone (`2026-10-20`) means all-day, and an all-day `--end` is exclusive: `--start 2026-10-20
--end 2026-10-23` covers the 20th, 21st and 22nd. Times are local: `2026-10-14 09:00`,
`tomorrow 15:00`, `14:00` (today), or RFC 3339. For a Google repeating event, changing or deleting
one occurrence changes the whole series; its time can only change in Google. A HEY repeating event
can be deleted (the whole series) but not changed here: change it in HEY.

`search` finds the events that have every word given in their title, location or notes, whatever the
case, in every account (`--account`, `--calendar` by ID or name, narrow it). It looks from a year back
to a year ahead unless `--since` and `--before` (the day after the last) say otherwise, shows the
first 20 (`--limit`, up to 500), what is still ahead first and then the past, the latest first, and
its summary says what it looked through. Google is asked through its own search, which matches
whole words (`dent` does not find "Dentist" there); iCloud and HEY have none, so their events of the
window are read and matched here, one read a week for HEY (about a hundred for the default two years:
narrow a long search of a HEY account with `--since` and `--before`). An account that could not be searched is
named in the summary and in the warnings. A calendar hidden in Google Calendar is not read, so naming it with
`--calendar` is an error that says so, not no events. `event show <id>` takes the ID any listing prints, one
occurrence of a repeating event included, and shows that occurrence's own times.

### For agents

`cloud-calendar skill install` installs the agent skill
([skills/cloud-calendar/SKILL.md](skills/cloud-calendar/SKILL.md)) to `~/.agents/skills/cloud-calendar`
for Codex, Pi and others, linked into `~/.claude/skills` for Claude Code; `cloud-calendar skill remove`
removes it, and a new release refreshes it automatically. Only a copy cloud-calendar wrote (marked
`.managed-by-cloud-calendar`) is ever changed.

Piped output is a JSON envelope:

```json
{"ok": true, "data": [...], "summary": "6 events in the week of 2026-10-12", "meta": {"warnings": []}}
```

`--quiet` prints only `data`, `--ids-only` one ID per line, `--count` the number of results, and
`--styled` forces text. Each event has `id`, `account`, `calendar_id`, `calendar`, `title`, `start`,
`end` (local RFC 3339, or `YYYY-MM-DD` for all-day with an exclusive end), `all_day`, `location`,
`notes` and `recurring`. `event show` adds `repeat` (how it repeats: an iCalendar rule from Google,
iCloud's and HEY's own words), `attendees` (`name`, `email`, `answer`: `accepted`, `declined`,
`tentative` or `pending`, and `organizer`), `alarms` (`minutes_before`, `how`), `link` and
`meeting_link`. An account that failed shows up in `meta.warnings` (`account`, `code`,
`message`) and doesn't fail the command. The command exits 0 when it succeeded and 1 when it
failed, as Omarchy's commands do. A failure writes `{"ok": false, "error": {"code", "message"}}` to
stderr (as text, `error: …`) and nothing to stdout, so stdout only ever carries results. `code` tells
the failures apart: `usage` (bad arguments), `bad_request`, `not_configured`, `account_unauthorized`
(sign in again), `keyring_unavailable`, `not_found` and `account_unavailable` (an account is
unreachable).

## Notifications

```sh
systemctl --user enable --now cloud-calendar-notify.timer
```

Every minute the timer runs `cloud-calendar notify`, which sends a notification through
`omarchy-notification-send` for each timed event starting within your lead time (10 minutes by
default), once. All-day events aren't notified. The coming week's events are cached for 10
minutes, so an event added in the last few minutes may not notify until the cache refreshes. Choose
the lead times in the config:

```toml
# ~/.config/cloud-calendar/config.toml
notify_minutes = [10, 1]
```

### For a program: `cloud-calendar watch`

`cloud-calendar watch` stays running and prints one JSON object a line for each timed event as it
reaches a lead time of `notify_minutes`, for a program
that reads a pipe (an agent that wants to know what is coming up). It shows no notification, needs
no timer, and leaves the notifier's cache alone.

```json
{"source":"calendar","id":"hey:900|1760018400|10","at":1760017800000,"from":"Work","title":"Dentist","text":"Dentist · in 10 min · 14:00–15:00 · Main St · Work","event":"hey:900","start":"2026-10-09T14:00:00Z","end":"2026-10-09T15:00:00Z","location":"Main St","minutes_before":10}
```

`at` is when the lead was reached, in Unix milliseconds. `--since <unix ms>` also prints the leads
reached since then for events that have not started (a day back at most), so a reader that was
away misses nothing still ahead. `--interval <seconds>` sets how often it looks (60 by default). At each look it prints every lead
that will be reached before the next one, so a line can come up to one interval early and no
interval, however long, loses an event.

## Bar widget

Your next event in Omarchy's bar: its start time and title ("14:30 Dentist"), "Now:" and the title while one is
on, and a calendar alone when nothing is left today. The calendar is dimmed while no account is linked, or while
nothing is checking for events. Times are written as your Omarchy language writes them, 12 or 24 hours.

![The widget in the bar, and the card under it listing a day of made-up events](preview.png)

A click drops a card from the bar, as Omarchy's own widgets do: today's events across every account, in order,
each with its time (or "all day") and its title, up to eight and then how many more; with nothing today, the next
day in the coming week that has something. Its one button opens Cloud Calendar. The widget shows times and titles
only, never an event's notes, place or people, and it changes nothing.

```sh
omarchy plugin add https://github.com/ferdousbhai/cloud-calendar.git --enable   # add it to the bar
omarchy plugin update ferdousbhai.cloud-calendar                                # update it
omarchy plugin remove ferdousbhai.cloud-calendar                                # remove it
```

After an update the bar may keep running the previous version: the Omarchy shell (up to at least 4.6.0rc2) re-creates an updated plugin from code it loaded earlier ([omacom/omarchy#21053](https://github.com/omacom/omarchy/issues/21053)). If it looks or behaves unchanged, run `omarchy restart shell` once; turning the plugin off and on is not enough.

It needs the `cloud-calendar` package, installed as [Install](#install) says, version 0.4.0 or later, with its
timer on (`systemctl --user enable --now cloud-calendar-notify.timer`). The widget asks no account anything and
makes no network request: it only reads the file `cloud-calendar notify` writes with each of the timer's runs,
`$XDG_RUNTIME_DIR/cloud-calendar/bar.json`, which only you can read:

```json
{"at":1796126400,"accounts":2,"failed":0,
 "events":[{"title":"Dentist","start":1796135400,"end":1796139000,"all_day":false}]}
```

`at`, `start` and `end` are unix seconds; an all-day event runs from the local midnight of its first day to that of
the day after its last. `accounts` is how many are linked and `failed` how many didn't answer the last read (their
events stay as they were last read). `events` holds today and the six days after, in start order: at most 40,
each title on one line of at most 80 characters. They come from the read the notifications already make every 10
minutes, so an event added in the last few minutes may take that long to show. Between two writes the widget moves
from one event to the next by itself, with one timer that runs only while an event is on or still to come today;
a file more than five minutes old reads as "not checking". Fields are only ever added to the file.

## Configuration

`~/.config/cloud-calendar/config.toml`, written when you link an account. Nothing secret is in it:

```toml
notify_minutes = [10]

[accounts.icloud]

[accounts.google]

[accounts.hey]
# account = "<hey linked-account id>"   # default: all
```

A second Google or HEY account is `account add google --name work`.

## Development

```sh
cargo test --workspace && cargo clippy --workspace --all-targets
```

Tests never touch a real account, keyring, bus or desktop. The CLI's end-to-end tests
(`crates/cloud-calendar/tests`) run the real binary on a private `dbus-daemon` carrying a fake
icloud-session and a fake Secret Service, against a fake icloud.com calendar service, with fake
`hey`, `gws` and notification commands selected by `CLOUD_CALENDAR_HEY_COMMAND`,
`CLOUD_CALENDAR_GWS_COMMAND` and `CLOUD_CALENDAR_NOTIFY_COMMAND`. They need `dbus-daemon`. A new
provider implements `Provider` in `provider.rs`, prefixes its IDs with its account name, and is
added to `provider::open`.

### Google sign-in (maintainers)

Cloud Calendar's Google sign-in is one OAuth client, `GOOGLE_CLIENT_ID` / `GOOGLE_CLIENT_SECRET` in
`crates/cloud-calendar-api/src/google.rs` (a desktop client's secret isn't secret): cloud-mail's
"Desktop app" client, in cloud-mail's Google Cloud project, which has:

- the **Google Calendar API** enabled (done);
- an OAuth consent screen published "In production" (test-mode sign-ins expire after 7 days).

The calendar scopes (`https://www.googleapis.com/auth/calendar.events` and
`https://www.googleapis.com/auth/calendar.calendarlist.readonly`) aren't listed on the consent
screen. Sign-in works without that, with the same "Google hasn't verified this app" warning as
Gmail's; listing them only matters for Google's app verification.

The browser sign-in asks for `SIGN_IN_SCOPES`: Cloud Calendar's scopes, Cloudmail's and Cloud
Contacts'. The same list is in `cloud-mail/crates/cloudmail-api/src/gmail.rs` and
`cloud-contacts/crates/cloud-contacts/src/google.rs`; a scope added to one app is added to all
three, or that app's users get a second browser sign-in. `Google::adopt` is what takes over
another app's sign-in.

A build can also use its own client with `CLOUD_CALENDAR_GOOGLE_CLIENT_ID` /
`CLOUD_CALENDAR_GOOGLE_CLIENT_SECRET`.

### Releasing (maintainers)

Native CI (`.github/workflows/packages.yml`) builds and tests the package on x86_64 and aarch64
runners for each version tag; `bin/check` checks every change locally before a push. To release version X.Y.Z, bump `version` in `Cargo.toml`
and `pkgver` in `packaging/aur/cloud-calendar/PKGBUILD`, commit, then:

```sh
git tag -a vX.Y.Z -m "Cloud Calendar X.Y.Z" && git push origin main vX.Y.Z
gh release create vX.Y.Z --draft --verify-tag --generate-notes
bin/release X.Y.Z
```

`bin/release` waits for the tag's CI run, checks the artifacts' source commit and metadata, signs
both packages and repository databases with the package-signing key (which must be in the local
keyring; it never enters CI) and publishes the release. `verify-release.yml` then installs it from
the one-liner on both architectures.

## License

MIT

## Optional Recall search

Use `~ QUERY` in the Calendar search field. Only events loaded for the selected account and period are ranked.

Recall is an optional extra. Normal operation never contacts it. Missing, incompatible, busy, or warming-up Recall leaves event text search available. Requests run in the background with a bounded wait. This project does not install Recall, download embedding weights, or start its own model runtime. When enabled, the owner-local Recall service owns one shared model cache and inference worker; records stay on this machine.
