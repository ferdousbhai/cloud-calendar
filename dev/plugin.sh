#!/usr/bin/env bash
# The bar widget (manifest.json, plugin/) reads the file `cloud-calendar notify` writes every minute
# (crates/cloud-calendar-api/src/bar.rs) and follows it by its changes, with no timer that polls: it is linted, then
# run in a Quickshell of its own, with no display, on stand-ins for the types it takes from the Omarchy shell
# (dev/plugin/qs/Ui) and the ones it reads its words, sizes and locale through (dev/plugin/qs/Commons), and handed
# files as the check writes them. Each has to show within seconds, the first one too; an event that begins or ends
# has to change the bar with nothing written; and a file left to go old has to read as a check gone.
#
# The card a click drops from the bar (plugin/Card.qml) is built there too, and every text it holds is read back:
# its summary, the day, each event's time and title, its button, and what that runs. A title is someone else's to
# choose: one shaped like markup has to stay the text it is, a long one is cut, and none may reach a command.
#
#   dev/plugin.sh
#
# Needs quickshell, qmllint and jq (Arch: quickshell, qt6-declarative, jq). Every event here is made up, and the
# runtime directory is the test's own: the running shell and the real check's file are never read.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$here/..
plugin=$root/plugin
# Qt 6's, which Arch keeps out of PATH; a plain `qmllint` may be an older Qt's, with other options.
qmllint=/usr/lib/qt6/bin/qmllint
[ -x "$qmllint" ] || qmllint=qmllint6
for tool in qs "$qmllint" jq; do
  command -v "$tool" >/dev/null || { echo "plugin: $tool is required" >&2; exit 1; }
done

# Every warning is an error here: QML reports a property that does not exist only as the file loads.
"$qmllint" -W 0 -I "$here/plugin" "$plugin/Widget.qml" "$plugin/Card.qml"
jq -e '.id == "ferdousbhai.cloud-calendar" and .entryPoints.barWidget == "plugin/Widget.qml" and .kinds == ["bar-widget"]' \
  "$root/manifest.json" >/dev/null || { echo "plugin: manifest.json is not this widget's" >&2; exit 1; }
# The plugin marketplace takes an id of at most 128 characters, a name, author and license of at most 120, a version of
# at most 64 and a description of at most 500.
jq -e '(.id | length) <= 128 and (.name | length) <= 120 and (.author | length) <= 120 and (.license | length) <= 120
  and (.version | length) <= 64 and (.description | length) <= 500' \
  "$root/manifest.json" >/dev/null || { echo "plugin: manifest.json: a field is longer than the plugin marketplace takes" >&2; exit 1; }
# Every catalog is a flat object of strings, or for a string that counts, of the forms its language has; and English
# has every word the widget and its card ask for, those asked for by a state's name too.
for catalog in "$plugin"/i18n/*.json; do
  jq -e 'type == "object" and all(.[]; type == "string" or (type == "object" and has("other") and all(.[]; type == "string")))' \
    "$catalog" >/dev/null || { echo "plugin: $catalog is not a flat catalog" >&2; exit 1; }
done
{
  grep -ohE '(strings|words)\.tn?\("[^"]*"' "$plugin"/*.qml | sed 's/.*("//; s/"$//' | grep -v '\.$'
  printf '%s\n' tip.done tip.free
  for state in absent stopped unlinked; do printf '%s\n' "tip.$state" "summary.$state" "card.$state"; done
} | sort -u | while IFS= read -r key; do
  jq -e --arg k "$key" 'has($k)' "$plugin/i18n/en.json" >/dev/null \
    || { echo "plugin: en.json lacks '$key'" >&2; exit 1; }
done
# A text reads its words as markup unless told not to, and the card's words are other people's: every Text the
# plugin writes says it is plain, on its next line.
for qml in "$plugin"/*.qml; do
  if awk '/(^|[^A-Za-z_.])Text \{/ { getline next_line; if (next_line !~ /textFormat: Text\.PlainText/) { print FILENAME ":" NR ": " $0; bad = 1 } } END { exit !bad }' "$qml"; then
    echo "plugin: a Text that is not plain text" >&2
    exit 1
  fi
done
# A timer that repeats is a poll.
if grep -n 'repeat: *true' "$plugin"/*.qml; then
  echo "plugin: the widget polls" >&2
  exit 1
fi
# `omarchy plugin add` clones the repository and refuses one that holds a symbolic link anywhere: none is tracked.
# Then Omarchy's own check, where there is an Omarchy, over the files as a clone has them.
if git -C "$root" rev-parse --is-inside-work-tree >/dev/null 2>&1; then
  links=$(git -C "$root" ls-files -s | awk '$1 == "120000" { print $4 }')
  [ -z "$links" ] || { echo "plugin: a tracked symbolic link, which \`omarchy plugin add\` refuses: $links" >&2; exit 1; }
  if command -v omarchy-plugin-validate >/dev/null; then
    as_cloned=$(mktemp -d /tmp/cloud-calendar-plugin.XXXXXX)
    (cd "$root" && git ls-files -z --cached --others --exclude-standard | while IFS= read -r -d '' file; do
      [ -e "$file" ] && { mkdir -p "$as_cloned/$(dirname "$file")"; cp -P "$file" "$as_cloned/$file"; }
    done)
    omarchy-plugin-validate "$as_cloned" >/dev/null || { rm -rf "$as_cloned"; exit 1; }
    rm -rf "$as_cloned"
  fi
fi

# Short: Quickshell puts a socket under the runtime directory, and a socket's path has little room.
work=$(mktemp -d /tmp/cloud-calendar-bar.XXXXXX)
shell=
broadway=
cleanup() {
  [ -n "$shell" ] && kill "$shell" 2>/dev/null || true
  [ -n "$broadway" ] && kill "$broadway" 2>/dev/null || true
  wait 2>/dev/null || true
  rm -rf "${work:?}"
}
trap cleanup EXIT
mkdir -p "$work/shell/Ui" "$work/shell/Commons" "$work/run" "$work/home" "$work/bin" "$work/sys"
chmod 700 "$work/run"
cp "$here/plugin/shell.qml" "$work/shell/"
cp -r "$plugin" "$work/shell/plugin"
cp "$here/plugin/qs/Ui/"* "$work/shell/Ui/"
cp "$here/plugin/qs/Commons/"* "$work/shell/Commons/"

# The widget asks whether Cloud Calendar is installed by its name on the path: the path it runs with here holds
# what it needs for that and, in bin, only what the test puts there.
for tool in sh mkdir; do ln -s "$(command -v "$tool")" "$work/sys/$tool"; done
qs=$(command -v qs)

# A Quickshell built with GTK (Omarchy's) exits where GTK finds no display, offscreen or not: it gets a broadway
# display of its own, which nothing shows, on a number and a port from this script's PID.
gdk=()
if command -v broadwayd >/dev/null; then
  display=$((200 + $$ % 700))
  XDG_RUNTIME_DIR="$work/run" broadwayd --address 127.0.0.1 --port $((20000 + $$ % 20000)) ":$display" >/dev/null 2>&1 &
  broadway=$!
  gdk=(GDK_BACKEND=broadway "BROADWAY_DISPLAY=:$display")
fi

# The test's day: a time zone in which it is now between ten and eleven in the morning, so that hours before and
# after now are today whenever the test runs. It has no summer time, so a day is 24 hours.
zone="TEST$((10#$(date -u +%H) - 10))"
now=$(date +%s)
midnight=$(TZ=$zone date -d 'today 00:00' +%s)
tomorrow=$((midnight + 86400))
hm() { TZ=$zone date -d "@$1" +%H:%M; }             # as a 24-hour desktop writes a time
ampm() { TZ=$zone date -d "@$1" '+%-I:%M %p'; }     # as a 12-hour one does
start_shell() { # extra environment...
  env -u WAYLAND_DISPLAY -u DISPLAY HOME="$work/home" XDG_RUNTIME_DIR="$work/run" XDG_CACHE_HOME="$work/home/cache" \
    XDG_CONFIG_HOME="$work/home/config" XDG_STATE_HOME="$work/home/state" XDG_DATA_HOME="$work/home/data" \
    PATH="$work/bin:$work/sys" TZ="$zone" "$@" \
    "${gdk[@]}" QT_QPA_PLATFORM=offscreen "$qs" --no-color -p "$work/shell" >"$work/log" 2>&1 &
  shell=$!
}
start_shell CLOUD_CALENDAR_TEST_BAR=1

# One event as the check writes it: title, start and end in seconds from now, and whether it is all-day.
event() { # title from to [all_day]
  jq -cn --arg title "$1" --argjson start $((now + $2)) --argjson end $((now + $3)) --argjson all_day "${4:-false}" \
    '{title: $title, start: $start, end: $end, all_day: $all_day}'
}
all_day() { jq -cn --arg title "$1" --argjson start "$2" --argjson end $(($2 + 86400)) '{title: $title, start: $start, end: $end, all_day: true}'; }
list() { local IFS=,; echo "[$*]"; }
# The file as the check writes it: whole beside the file, then moved over it.
say() { # accounts failed events-json [age-in-seconds]
  mkdir -p "$work/run/cloud-calendar"
  printf '{"at":%s,"accounts":%s,"failed":%s,"events":%s}' $(($(date +%s) - ${4:-0})) "$1" "$2" "$3" \
    >"$work/run/cloud-calendar/bar.json.part"
  mv "$work/run/cloud-calendar/bar.json.part" "$work/run/cloud-calendar/bar.json"
}
# What the widget, the card or the bar last said has to become this within the seconds given. A time's own narrow
# space, which a 12-hour locale may write before AM, counts as a space.
last() { # what seconds expected
  local got=
  for _ in $(seq $(($2 * 10))); do
    got=$(sed -n "s/.*$1: //p" "$work/log" | tail -n 1 | sed 's/\xe2\x80\xaf/ /g; s/\xc2\xa0/ /g')
    [ "$got" = "$3" ] && return
    kill -0 "$shell" 2>/dev/null || break
    sleep 0.1
  done
  echo "plugin: expected $1 '$3', the widget says '$got'" >&2
  cat "$work/log" >&2
  exit 1
}
shows() { last standing "$1" "$2"; }   # `state [dim] [waiting] | bar | tooltip`
reads() { last card "$1" "$2"; }       # every text of the card, in order
ran() { last ran "$1" "$2"; }          # the last command handed to the bar
# Asks the shell the widget runs in to do something (dev/plugin/shell.qml).
ask() {
  printf '%s\n' "$1" >"$work/run/cloud-calendar-test.part"
  mv "$work/run/cloud-calendar-test.part" "$work/run/cloud-calendar-test"
}
# A text the card would read as markup fails, whenever it was shown.
plain() {
  if grep -n 'RICH(' "$work/log"; then
    echo "plugin: the card reads a title as markup" >&2
    exit 1
  fi
}
folder_made() {
  for _ in $(seq 100); do
    [ -d "$work/run/cloud-calendar" ] && break
    sleep 0.1
  done
  [ -d "$work/run/cloud-calendar" ] || { echo "plugin: the widget did not make the folder it watches" >&2; exit 1; }
  # so that the watch is set before the first file, as it is long before a check's
  sleep 0.5
}
open='Open Cloud Calendar'
timer_off="Cloud Calendar's event check isn't running. It writes what the bar shows, from version 0.4.0 on. Turn it on in a terminal: systemctl --user enable --now cloud-calendar-notify.timer"

# Nothing is installed and nothing is written: a dim calendar, and a card that says what to install, with nothing
# to open.
shows 10 "absent dim | 󰃭 | Cloud Calendar isn't installed"
folder_made
reads 5 'Cloud Calendar | NOT INSTALLED | Install the cloud-calendar package to see your day here.'
# Installed, and its timer is off (or it is a Cloud Calendar from before the file): said so, with the way to turn
# it on. The button opens the app, by these words and no others.
printf '#!/bin/sh\n' >"$work/bin/cloud-calendar"
chmod +x "$work/bin/cloud-calendar"
ask look
shows 5 "stopped dim | 󰃭 | Cloud Calendar isn't checking for events"
reads 5 "Cloud Calendar | NOT CHECKING FOR EVENTS | $timer_off | $open"
ask "click $open"
ran 5 'cloud-calendar open'
# No account is linked: a calendar of its own, dim.
say 0 0 '[]'
shows 5 'unlinked dim | 󰭦 | Cloud Calendar: no calendar linked'
reads 5 "Cloud Calendar | NO CALENDAR LINKED | Link iCloud, Google or HEY in Cloud Calendar. | $open"
# Linked, and the week is empty: the calendar alone, not dim, and no timer waiting on anything.
say 2 0 '[]'
shows 5 'clear | 󰃭 | Nothing today'
reads 5 "Cloud Calendar | NOTHING TODAY | Nothing in the next 7 days. | $open"

# A day: an all-day event, one that is over, and two to come. The bar names the next by its start; the card lists
# them all in order.
day=$(list "$(all_day 'Conference' "$midnight")" "$(event 'Standup' -7200 -3600)" "$(event 'Dentist' 7200 10800)" "$(event 'Call with Dana' 14400 16200)")
say 2 0 "$day"
shows 5 "next waiting | 󰃭 $(hm $((now + 7200))) Dentist | Next at $(hm $((now + 7200))): Dentist"
reads 5 "Cloud Calendar | 4 EVENTS TODAY | Today | all day | Conference | $(hm $((now - 7200))) | Standup | $(hm $((now + 7200))) | Dentist | $(hm $((now + 14400))) | Call with Dana | $open"
# An account that did not answer is said, beside what the others gave.
say 2 1 "$day"
reads 5 "Cloud Calendar | 4 EVENTS TODAY · 1 ACCOUNT DIDN'T ANSWER | Today | all day | Conference | $(hm $((now - 7200))) | Standup | $(hm $((now + 7200))) | Dentist | $(hm $((now + 14400))) | Call with Dana | $open"
# One that is on now is said to be, with the next in the tooltip. An all-day event never is "on now".
say 2 0 "$(list "$(all_day 'Conference' "$midnight")" "$(event 'Planning' -600 3000)" "$(event 'Dentist' 7200 10800)")"
shows 5 "now waiting | 󰃭 Now: Planning | On now until $(hm $((now + 3000))): Planning · Next at $(hm $((now + 7200))): Dentist"
# Only what is over is left: the calendar alone again, and nothing waits.
say 2 0 "$(list "$(event 'Standup' -7200 -3600)")"
shows 5 'clear | 󰃭 | Nothing more today'
reads 5 "Cloud Calendar | 1 EVENT TODAY | Today | $(hm $((now - 7200))) | Standup | $open"

# Time passes and nothing is written: an event begins in three seconds and ends three after. The bar goes from its
# start time to "now" to the calendar alone by the widget's one timer, which then stops.
now=$(date +%s)
say 2 0 "$(list "$(event 'Quick sync' 3 6)")"
shows 5 "next waiting | 󰃭 $(hm $((now + 3))) Quick sync | Next at $(hm $((now + 3))): Quick sync"
shows 6 "now waiting | 󰃭 Now: Quick sync | On now until $(hm $((now + 6))): Quick sync"
shows 6 'clear | 󰃭 | Nothing more today'

# Nothing today: the card shows the next day that has something, by name.
now=$(date +%s)
say 2 0 "$(list "$(event 'Breakfast' $((tomorrow + 32400 - now)) $((tomorrow + 36000 - now)))" "$(all_day 'Holiday' $((tomorrow + 86400)))")"
shows 5 'clear | 󰃭 | Nothing today'
reads 5 "Cloud Calendar | NOTHING TODAY | Tomorrow | 09:00 | Breakfast | $open"
say 2 0 "$(list "$(all_day 'Holiday' $((tomorrow + 86400)))" "$(event 'Flight' $((tomorrow + 86400 + 50400 - now)) $((tomorrow + 86400 + 57600 - now)))")"
reads 5 "Cloud Calendar | NOTHING TODAY | $(TZ=$zone LC_ALL=C date -d "@$((tomorrow + 86400))" '+%A %-d %B') | all day | Holiday | 14:00 | Flight | $open"

# More than the card has room for: eight, beginning with the first that is not over, and how many on either side.
many=()
for i in 1 2 3; do many+=("$(event "Past $i" $((-3600 * (4 - i))) $((-3600 * (4 - i) + 600)))"); done
for i in $(seq 1 9); do many+=("$(event "Later $i" $((i * 1800)) $((i * 1800 + 600)))"); done
say 2 0 "$(list "${many[@]}")"
rows=
for i in $(seq 1 8); do rows+="$(hm $((now + i * 1800))) | Later $i | "; done
reads 5 "Cloud Calendar | 12 EVENTS TODAY | Today | 3 earlier | ${rows}and 1 more | $open"

# A title is someone else's to choose. Markup in one stays the text it is, in the card as it is and in the bar's
# tooltip with look-alikes for its brackets; a long one is cut for the bar and for the card; a quote ends nothing,
# and the button runs what it always runs.
long=$(printf 'x%.0s' $(seq 300))
markup='<b>Bold</b> <img src="file:///etc/passwd">'
say 2 0 "$(list "$(event "$markup" 3600 7200)" "$(event "'; touch $work/pwned; '" 7200 9000)" "$(event "$long" 9000 9900)")"
shows 5 "next waiting | 󰃭 $(hm $((now + 3600))) ${markup:0:23}… | Next at $(hm $((now + 3600))): ‹b›Bold‹/b› ‹img src=\"file:///etc/passwd\"›"
reads 5 "Cloud Calendar | 3 EVENTS TODAY | Today | $(hm $((now + 3600))) | $markup | $(hm $((now + 7200))) | '; touch $work/pwned; ' | $(hm $((now + 9000))) | ${long:0:120} | $open"
ask "click $open"
ran 5 'cloud-calendar open'
plain
# The file is only a file. Entries that are no events are passed over, an event with no title has a word for it, a
# title's line ends are spaces, and of a list far too long only the first sixty are read.
say 2 0 "$(jq -cn --argjson s $((now + 3600)) '[null, 7, "x", {title: "No times"}, {title: 9, start: $s, end: ($s + 600)}, {title: "Two\nlines\tof it", start: ($s + 600), end: ($s + 900), notes: "never shown", location: "nor this"}]')"
reads 5 "Cloud Calendar | 2 EVENTS TODAY | Today | $(hm $((now + 3600))) | (no title) | $(hm $((now + 4200))) | Two lines of it | $open"
say 2 0 "$(jq -cn --argjson s $((now + 600)) '[range(0; 500) | {title: "Event \(. + 1)", start: ($s + . * 10), end: ($s + . * 10 + 5), all_day: false}]')"
rows=
for i in $(seq 1 8); do rows+="$(hm $((now + 600 + (i - 1) * 10))) | Event $i | "; done
reads 5 "Cloud Calendar | 60 EVENTS TODAY | Today | ${rows}and 52 more | $open"
# A file that is no JSON reads as no check, not as the one before.
printf 'half a fi' >"$work/run/cloud-calendar/bar.json"
shows 5 "stopped dim | 󰃭 | Cloud Calendar isn't checking for events"
[ ! -e "$work/pwned" ] || { echo "plugin: a title was run" >&2; exit 1; }

# A check that stopped: its last file is three seconds from old, and nothing more is written. The event it named
# is not shown as if someone were still looking.
now=$(date +%s)
say 2 0 "$(list "$(event 'Dentist' 7200 10800)")" 297
shows 5 "next waiting | 󰃭 $(hm $((now + 7200))) Dentist | Next at $(hm $((now + 7200))): Dentist"
shows 6 "stopped dim | 󰃭 | Cloud Calendar isn't checking for events"
# One that comes back is believed at once.
say 2 0 "$(list "$(event 'Dentist' 7200 10800)")"
shows 5 "next waiting | 󰃭 $(hm $((now + 7200))) Dentist | Next at $(hm $((now + 7200))): Dentist"
# The words come from the catalog, and follow it as it changes.
jq '.["bar.next"] = "%2 at %1"' "$plugin/i18n/en.json" >"$work/shell/plugin/i18n/en.json.part"
mv "$work/shell/plugin/i18n/en.json.part" "$work/shell/plugin/i18n/en.json"
shows 5 "next waiting | 󰃭 Dentist at $(hm $((now + 7200))) | Next at $(hm $((now + 7200))): Dentist"

# With an Omarchy installed, once more on the shell's own components in place of the stand-ins: the widget and its
# card have to load on them without an error and read the same, a title shaped like markup too, with times as the
# shell's own locale writes them (English, where no language is picked: twelve hours). This is the nearest thing to
# the bar itself that needs no display, and it is what tells of a shell that changed under us. (The shell's own
# button asks more of a bar than the test has, so nothing is clicked here.)
real=${OMARCHY_SHELL_DIR:-/usr/share/omarchy/shell}
if [ -d "$real/Ui" ] && [ -d "$real/Commons" ]; then
  kill "$shell" 2>/dev/null || true
  wait "$shell" 2>/dev/null || true
  rm -rf "$work/shell" "$work/run/cloud-calendar" "$work/log" "$work/bin/cloud-calendar"
  mkdir -p "$work/shell"
  for part in "$real"/*; do
    [ "$(basename "$part")" = shell.qml ] || ln -s "$part" "$work/shell/$(basename "$part")"
  done
  cp "$here/plugin/shell.qml" "$work/shell/"
  cp -r "$plugin" "$work/shell/plugin"
  start_shell
  shows 15 "absent dim | 󰃭 | Cloud Calendar isn't installed"
  folder_made
  reads 8 'Cloud Calendar | NOT INSTALLED | Install the cloud-calendar package to see your day here.'
  now=$(date +%s)
  say 1 0 "$(list "$(all_day 'Conference' "$midnight")" "$(event '<img src=x> review' 7200 10800)")"
  shows 8 "next waiting | 󰃭 $(ampm $((now + 7200))) <img src=x> review | Next at $(ampm $((now + 7200))): ‹img src=x› review"
  reads 8 "Cloud Calendar | 2 EVENTS TODAY | Today | all day | Conference | $(ampm $((now + 7200))) | <img src=x> review | $open"
  say 0 0 '[]'
  shows 8 'unlinked dim | 󰭦 | Cloud Calendar: no calendar linked'
  plain
  if grep -E 'Failed to load|is not installed|unavailable|TypeError|ReferenceError|is not a type|Unable to assign|non-existent property' "$work/log"; then
    echo "plugin: the widget did not load cleanly on the Omarchy shell at $real" >&2
    exit 1
  fi
  echo "plugin: also passed on the Omarchy shell at $real"
else
  echo "plugin: no Omarchy shell at $real, so only the stand-ins were tried"
fi

echo "plugin: passed"
