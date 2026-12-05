# cloud-calendar

iCloud, Google and HEY calendars merged on Omarchy/Arch: a GTK4 app, an agent-friendly CLI and
event notifications through `omarchy-notification-send`. Calendar sibling of cloud-mail.

## Code index

- `crates/cloud-calendar-api` — the library both front ends share. One `Provider` trait
  (`provider.rs`, opened by `provider::open`) with `icloud.rs` (icloud.com's calendar service via
  the shared `icloud-session` client), `google.rs` (shells out to `gws`; holds the OAuth client
  ID/secret) and `hey.rs` (shells out to `hey`); `unified.rs` merges accounts, so one failing
  account becomes a warning, not an error; `accounts.rs` links/removes accounts; `notify.rs` is
  the notification cache and sender; `watch.rs` is `cloud-calendar watch`, the same leads as JSON lines for a
  program, with a cache of its own; `config.rs` reads `~/.config/cloud-calendar/config.toml`;
  `time.rs` parses dates (`tomorrow 15:00`, `+N`, RFC 3339); `error.rs` gives each error kind its
  stable `code`.
- `crates/cloud-calendar` — `cloud-calendar` CLI (clap, `src/cli.rs`; output modes in
  `src/main.rs`, text rendering in `src/render.rs`). `tests/cli.rs` runs the real binary against
  fakes (`tests/fakes/`, `tests/fake-{gws,hey,notify}`).
- `crates/cloud-calendar-gtk` — GTK4 app (`ui.rs` week/agenda view, the shortcut overlay and the keys, `editor.rs`,
  `accounts.rs`; every job that writes goes through `work.rs`, on `omui::background`, which holds the application
  until it is done). Every visible string goes through omui's `tr`/`tr!`, is listed in `src/i18n/en.json` (the
  catalog test checks it), and follows a language switch live (`i18n::bind*`, `ui::Live`, `Ui::redraw`). Its one
  name is `cloud-calendar`: omui sets the Wayland app id to it (`omui::application`'s short name, and
  `omui::name_window` for the editor and Accounts, which are kept out of the application); the GApplication id,
  which needs a dot, stays `com.ferdousbhai.CloudCalendar`; `cloud-calendar open` execs the binary, which the package installs as
  `/usr/lib/cloud-calendar/cloud-calendar-gtk`. The
  look, the Omarchy theme, the icons and the shared widgets are omui's (git dependency pinned by
  `rev` in its `Cargo.toml`); `style.css` holds only the calendar's own rules, on omui's `@om_*`
  colours and `--om-radius*`. `data/` holds `cloud-calendar.desktop` and `cloud-calendar.svg`.
- Notification text (`notify.rs`) is translated by the library's own small reader of the same catalogs
  (`cloud-calendar-api/src/i18n.rs`, `src/i18n/en.json`), since the CLI links no GTK; the app's tests run omui's
  catalog check over it.
- `manifest.json`, `plugin/` — the bar widget for Omarchy's shell (Quickshell QML; id `ferdousbhai.cloud-calendar`, a
  permanent name), installed apart from the package by `omarchy plugin add <this repository>`: `Widget.qml` is the
  bar's label and all its reckoning, `Card.qml` the card a click drops, `i18n/en.json` its words. It only reads
  `$XDG_RUNTIME_DIR/cloud-calendar/bar.json`, which `notify::run` writes every minute through
  `cloud-calendar-api/src/bar.rs` (whose header has the file's shape: fields are only ever added, since the widget
  and the package update apart). `dev/plugin.sh` (in bin/check, group `plugin`) lints it and runs it with no
  display on made-up events, on the stand-ins in `dev/plugin/` and then on the installed Omarchy shell's own
  components. `omarchy plugin add` refuses a repository with a symbolic link anywhere in it, so none is tracked
  here (CLAUDE.md is a one-line file that includes AGENTS.md), which that script holds to. The package ships none
  of it. `preview.png` at the root is its picture, on made-up events: the plugin marketplace reads it by that name
  and place, and README.md shows it.
- `packaging/aur/cloud-calendar/PKGBUILD` — the package (the CLI, the window under `/usr/lib/cloud-calendar/`,
  systemd user units, and `packaging/compat/cloud-calendar-gtk`, the old command kept for bindings and older
  notifications).
  `packaging/systemd/` — `cloud-calendar-notify.{service,timer}` (runs `cloud-calendar notify`
  every minute). `packaging/repo/` — the signed-repo `install.sh` (which also brings an installed package up to date and
  installs the agent skill for the desktop user) and its tests. `packaging/check-links.sh` lists
  the shared libraries a binary may link and the newest glibc it may need, so that a package built on the newest
  ring loads on the older ones: the PKGBUILD's `package()` runs it over all it ships, `bin/check` over its own builds.
- `bin/build-package <arch>` — native, unsigned package build; `bin/arch-run` wraps it in a disposable Arch chroot for CI;
  `bin/release <version>` — maintainer-only signing and publishing; `bin/verify-release`.

## Commands

```sh
bin/check                        # rustfmt, clippy -D warnings, tests, app QA, the bar widget, installer tests; CI (check.yml) runs it
bin/check --changed              # only what the change can affect; .githooks/pre-push runs it so, against what the remote has
CHECK_NO_GTK=1 bin/check         # without gtk4: the CLI and the library alone (otherwise missing gtk4 fails it)
CHECK_NO_PLUGIN=1 bin/check      # without quickshell, qt6-declarative and jq: the bar widget unchecked
dev/plugin.sh                    # the bar widget alone, in seconds (in bin/check)
git config core.hooksPath .githooks   # once per clone (NO_CHECK=1 skips the hook)
cargo build --release            # target/release/cloud-calendar and cloud-calendar-gtk (what `cloud-calendar open` runs)
dev/preview.sh week /tmp/week.png  # the app on the fakes in a nested Hyprland, as a screenshot
cargo build -p cloud-calendar-gtk --features qa && dev/qa.sh target/debug/cloud-calendar-gtk dev/qa/*.jsonl  # in bin/check
bash packaging/repo/test.sh && python3 packaging/repo/test_arch.py   # installer tests (in bin/check)
bin/build-package "$(uname -m)"  # full package build as a regular Arch user
sudo bin/arch-run bin/build-package "$(uname -m)" /output  # disposable native Arch chroot
```

CLI tests need `dbus-daemon`; they never touch a real account, keyring, bus or desktop. The fakes
are selected with `CLOUD_CALENDAR_{HEY,GWS,NOTIFY}_COMMAND`. Look at the app only through
`dev/preview.sh` (its header lists the scenes and themes): it has a private HOME and D-Bus, so no
window opens on the desktop and no real account is read. `dev/qa/*.jsonl` drive the app on the same
fakes through omui's scripted QA (feature `qa`, which release builds and the PKGBUILD leave off):
`dev/qa.sh` runs them on a private broadway display with no session bus, and any GTK warning fails a
run. Widgets are found by accessible name, so two that look alike get their own
(`Property::Label`). A script line `@open <event id>` starts the app as `cloud-calendar open <event id>` does, `@gws <count> <pattern>` checks what reached the stand-in Google, and `@sibling <app>/gws/<account> <address>` stages another Cloud app's Google sign-in (the run then uses the built-in client). README.md's
picture is `docs/screenshot.png`, taken by `dev/qa/accounts.jsonl`. `dev/qa/language.jsonl` switches the language with omui's QA
`language` command into `dev/qa/da.json` (a few Danish strings only QA builds carry, registered by `main.rs`) and opens the shortcut overlay. Shots of the main window go to `CLOUD_CALENDAR_QA_SHOTS`; the editor and
Accounts are windows of their own, which `shot` does not take, so their pictures are preview.sh's.

`bin/check --changed [BASE]` runs only the groups of checks (`rust`: clippy and the tests; `qa`: the window QA; `plugin`: the bar widget) that
the files differing between BASE and the working tree can affect, and says first which and why (`--list`: says it
and runs nothing; BASE defaults to where HEAD left origin's main). The rules are the table in
`bin/check-changed.rules`, one line a path pattern, with the links folders do not show (SKILL.md is compiled into the
command line, `tests/cli.rs` runs `packaging/compat/cloud-calendar-gtk`, the window QA runs on the CLI tests' fakes
and compiles `dev/qa/da.json` in): a new such link is a new line there and an example in `bin/check-changed.cases`. A path no rule covers, a base
this clone lacks, and anything the build or the check is made of (Cargo.toml, Cargo.lock, bin/check, the workflows)
run everything, as `CHECK_ALL=1` does; `bin/test-check-changed`, which bin/check always runs, holds it to that.
`bin/check-changed`, `bin/test-check-changed` and the hook are the same file in each Cloud app. The hook checks a
push so, and CI a push to main, against the commit main was at when that commit's own run passed. Everything still
runs for a tag, a pull request, by hand (Actions, "Run workflow") and on main every night; a group that was skipped
is named in the last line and in the run's summary, and has not passed.

## Conventions and gotchas

- The CLI prints a JSON envelope `{ok, data, summary, meta: {warnings}}` when piped (or `--json`);
  `--quiet`, `--ids-only`, `--count`, `--styled` change that. Exit 0 on success and 1 on any failure
  (Omarchy's convention); a failure goes to stderr only, as `{ok: false, error: {code, message}}`
  unless output is text, and its `code` (`ErrorKind::code`, or `usage`) is what tells failures apart.
  Keep new commands on this contract; destructive commands take `--yes`.
- A command that shows events says so where `GHOST_SOURCES` names a file (the CLI's `sources.rs`): a line an
  event, `listed` for a listing's or a search's (`agenda`, `today`, `week`, `search`; the first 100) and `read` for
  one shown in full (`event show`), which Ghost draws as cards under its answer (Ghost's CONTRACTS.md, "Sources").
  It is no part of a command's output, and the skill does not speak of it: the model is told nothing. A command
  hands its events to `Out::shown` and `main` says them, unless only their number is printed (`--count`), which
  shows none. `cloud-calendar open <id>` is the command Ghost's bar is to open a card by, with the line's `id` as
  one argument (its bar does not yet: `cloud-calendar` is not among the apps in `OPENS` of Ghost's
  `packages/bar/src/bar.rs`, so a calendar card is a plain row there until it is), so every ID a line says
  must be one `open` takes (`provider::valid_event_id`, then the account's `is_event_id`; the CLI test
  `open_takes_the_id_of_every_event_a_command_shows_and_nothing_else` holds the two together), and anything else is
  a usage error that opens nothing.
- `cloud-calendar open <id>` hands the window `open <id>`; the window's `main.rs` checks it again and activates its
  application action `show-event`, which reaches the app already running, and `Ui::show_event` reads the event
  (`Provider::event`), moves to its week and opens it. `dev/qa/open-event.jsonl` runs both: `@open <id>` in a script
  starts the app so, and the action is what a second launch sends.
- `search` reads each account's events of the window (`Provider::events`, every page of them; HEY one
  `hey event week` a week of it) and `Calendars::search` keeps what has every word in the title, location or notes
  (`Event::has_words`), so a part of a word matches alike in every account. Google's own search (`q`) is not used: it
  finds whole words only.
- IDs are prefixed with the account name (`icloud:…`, `google:…`, `hey:…`); a new provider must
  do the same and be added to `provider::open`.
- No secrets of its own: iCloud uses icloud-session (git dependency pinned by `rev` in the root
  `Cargo.toml`, from icloud-for-omarchy), Google uses `gws` with state in
  `~/.config/cloud-calendar/gws/<name>`, HEY uses `hey` and the keyring. The config file holds
  nothing secret.
- One Google sign-in serves Cloudmail, Cloud Calendar and Cloud Contacts: they share the OAuth client, the
  browser sign-in asks for all three apps' scopes (`google::SIGN_IN_SCOPES`, the same list in each app), and an
  account that isn't signed in first copies a working sign-in from the other two apps' gws directories
  (`Google::adopt`, from `accounts::sign_in`). It is a copy, never a shared directory. Several Google accounts
  are accounts of their own names (`--name`; the window's Google button uses `accounts::next_name`); each keeps
  its address in `gws/<name>/address`, a new one takes over an address not linked here yet, one signed in again
  only its own, and `add` refuses an address another account has. With several addresses to take over, the
  window's Google button asks which (`accounts::google_candidates`; `Link::Google { browser: true }` is its
  "Another account…", which takes over nothing).
- Provider limits are deliberate (repeating iCloud events read-only, HEY edits drop countdowns and
  need both start and end); keep the CLI/editor warnings (`edit_side_effects`) in sync with them.
- The app's binary holds omui's Strata-derived code and Lucide icons: a change of the omui `rev`
  keeps `THIRD_PARTY_NOTICES.md` (installed by the PKGBUILD) true.
- Release: bump `version` in the root `Cargo.toml` and `pkgver` in the PKGBUILD together; if
  `packaging/repo/install.sh` changed since the last release, point the install commands in `README.md` and
  `skills/cloud-calendar/SKILL.md` at this version and the file's new SHA-256 (`packaging/repo/test.sh` says which
  pages; `bin/release` refuses a release whose pages name an install.sh that is not its own); tag
  `vX.Y.Z`, draft the GitHub release, then `bin/release X.Y.Z` (signing key lives only in the
  maintainer's keyring, never CI; it waits for the tag's own Check run, which is always the full check, and refuses
  without it). Do not run release scripts unless asked.
