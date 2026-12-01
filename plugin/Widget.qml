// Cloud Calendar in the bar: the next event today as its start time and
// title, or the one that is on now; a calendar alone when nothing is left
// today. Every minute Cloud Calendar's own event check (`cloud-calendar
// notify`, run by cloud-calendar-notify.timer) writes the week's events to a
// small file in the session's runtime directory
// (crates/cloud-calendar-api/src/bar.rs), and this watches the file: nothing
// here asks an account anything, and nothing here polls. Between two writes
// the label stays right by itself: the file holds each event's start and
// end, and one timer waits for the next of those, only while an event is
// on or still to come today.
//
// A click drops a card from the bar (Card.qml): today's agenda, or the next
// day that has one, and a button that opens Cloud Calendar. Times and titles
// are all it shows of an event.
//
// This widget is installed apart from the package, so it reads a file from
// an older or newer Cloud Calendar too: a field it doesn't find counts as
// empty.
import QtQuick
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

BarWidget {
  id: root
  moduleName: "ferdousbhai.cloud-calendar"
  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  // The check writes every minute; a file this old, in seconds, was left by
  // one that no longer runs.
  readonly property int oldAfter: 300
  // Where the file is; a preview of the widget points it elsewhere.
  property string folder: Quickshell.env("XDG_RUNTIME_DIR") + "/cloud-calendar"
  // A title is whoever sent the invitation's to choose, and the file is only
  // a file: neither is trusted to be short.
  readonly property int eventsRead: 60
  readonly property int titleLength: 120
  readonly property int barTitleLength: 24
  readonly property int rowsShown: 8

  // The file as last read: { at, accounts, failed, events: [{ title, start,
  // end, all_day }] }, times in unix seconds.
  property var said: ({})
  // The time everything here is worked out for, in milliseconds: set when
  // the file is read, when the card opens, and when the timer below runs out.
  property real now: Date.now()

  readonly property real at: Number(said.at) > 0 ? Number(said.at) * 1000 : 0
  readonly property bool fresh: at > 0 && now - at < oldAfter * 1000
  readonly property int accounts: Math.max(0, Math.floor(Number(said.accounts) || 0))
  readonly property int failed: Math.max(0, Math.floor(Number(said.failed) || 0))

  // The events, each { title, start, end, allDay } with times in
  // milliseconds, in start order.
  readonly property var events: {
    var out = []
    var listed = fresh && Array.isArray(said.events) ? said.events : []
    for (let i = 0; i < listed.length && out.length < eventsRead; i++) {
      const e = listed[i]
      if (!e || typeof e !== "object") continue
      const start = Number(e.start) * 1000
      const end = Number(e.end) * 1000
      if (!isFinite(start) || !isFinite(end) || start <= 0) continue
      out.push({
        title: typeof e.title === "string" ? e.title.replace(/\s+/g, " ").trim().slice(0, titleLength) : "",
        start: start,
        end: Math.max(start, end),
        allDay: e.all_day === true
      })
    }
    out.sort(function(a, b) { return a.start - b.start || (b.allDay ? 1 : 0) - (a.allDay ? 1 : 0) })
    return out
  }

  // A day's first moment, and the next day's, where this computer is.
  function dayOf(ms) {
    var d = new Date(ms)
    return new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()
  }
  function dayAfter(day) {
    var d = new Date(day)
    return new Date(d.getFullYear(), d.getMonth(), d.getDate() + 1).getTime()
  }
  function during(day) {
    var end = dayAfter(day)
    return events.filter(function(e) { return e.start < end && (e.end > day || e.start >= day) })
  }
  readonly property real today: dayOf(now)
  readonly property real tomorrow: dayAfter(today)
  readonly property var agenda: during(today)
  // What the bar speaks of: events with a time of day that begin today.
  readonly property var timed: agenda.filter(function(e) { return !e.allDay && e.start >= root.today })
  // The one on now, the latest to begin if there are several.
  readonly property var current: {
    var found = null
    for (let i = 0; i < timed.length; i++) if (timed[i].start <= now && now < timed[i].end) found = timed[i]
    return found
  }
  readonly property var next: {
    for (let i = 0; i < timed.length; i++) if (timed[i].start > now) return timed[i]
    return null
  }
  // With nothing today: the first later day with something on it.
  readonly property real laterDay: {
    if (agenda.length > 0) return 0
    for (let i = 0; i < events.length; i++) if (events[i].end > tomorrow || events[i].start >= tomorrow)
      return Math.max(tomorrow, dayOf(events[i].start))
    return 0
  }

  // absent: no Cloud Calendar here. stopped: nothing is writing the file.
  // unlinked: no account. now, next: an event is on, or still to come today.
  // clear: nothing is left today.
  readonly property string state_: !fresh ? (installed ? "stopped" : "absent")
    : accounts === 0 ? "unlinked"
    : current ? "now"
    : next ? "next"
    : "clear"

  // The next moment the label changes with nothing written: an event today
  // begins or ends, or the file goes old. None once nothing is on or to come.
  readonly property real wake: {
    if (state_ !== "now" && state_ !== "next") return 0
    var soonest = at + oldAfter * 1000
    for (let i = 0; i < timed.length; i++) {
      if (timed[i].start > now) soonest = Math.min(soonest, timed[i].start)
      if (timed[i].end > now) soonest = Math.min(soonest, timed[i].end)
    }
    return soonest
  }
  onWakeChanged: arm()
  function arm() {
    if (wake > 0) {
      waiting.interval = Math.max(200, wake - Date.now() + 100)
      waiting.restart()
    } else {
      waiting.stop()
    }
  }
  // Whether it waits, for whoever checks that an idle widget does not.
  readonly property alias ticking: waiting.running
  Timer {
    id: waiting
    onTriggered: { root.now = Date.now(); root.arm() }
  }

  function read(text) {
    var line = {}
    try { line = JSON.parse(text) } catch (e) { line = {} }
    said = line && typeof line === "object" ? line : {}
    now = Date.now()
    arm()
  }
  FileView {
    id: view
    path: root.folder + "/bar.json"
    watchChanges: true
    printErrors: false
    onLoaded: root.read(view.text())
    onLoadFailed: root.read("")
    onFileChanged: reload()
  }

  // A watch tells of the file arriving and being replaced only in a folder
  // that is there as the watch is set, and at login the bar may start before
  // the first check: so the folder is made here first, and the file read
  // again. The same run says whether Cloud Calendar is installed. It runs as
  // the widget starts and each time the card opens, never on a timer.
  property bool installed: true
  property var lookup: ["sh", "-c", 'mkdir -p -m 700 "$1"; command -v cloud-calendar >/dev/null 2>&1 && echo installed; true', "sh", root.folder]
  function look() { looking.running = true }
  Process {
    id: looking
    running: true
    command: root.lookup
    stdout: StdioCollector {
      onStreamFinished: root.installed = String(text).trim() === "installed"
    }
    onExited: view.reload()
  }

  // The widget's words, in the language picked in Omarchy and followed as it
  // changes (i18n/en.json and its translations).
  Commons.Translations { id: strings; directory: Qt.resolvedUrl("i18n") }

  // A time of day as the desktop writes one, 12 or 24 hours with it. The
  // narrow space some locales put before AM is a plain one here: the bar's
  // font has none, and the line would be set in another.
  function clock(ms) {
    return new Date(ms).toLocaleTimeString(Qt.locale(Commons.I18n.formatLocale), Locale.ShortFormat).replace(/[\u202f\u00a0]/g, " ")
  }
  // A day by name: "Thursday 3 December".
  function dayName(day) {
    if (day === tomorrow) return strings.t("card.tomorrow")
    return new Date(day).toLocaleDateString(Qt.locale(Commons.I18n.formatLocale), "dddd d MMMM")
  }
  function titled(event) { return event.title !== "" ? event.title : strings.t("untitled") }
  function shortened(text) {
    return text.length > barTitleLength ? text.slice(0, barTitleLength - 1).trim() + "…" : text
  }

  // The bar's tooltip may read its text as markup, and a title is someone
  // else's to choose: angle brackets are shown as look-alikes, never as a
  // tag.
  function plain(text) {
    return String(text).replace(/</g, "‹").replace(/>/g, "›")
  }

  readonly property string glyph: state_ === "unlinked" ? "󰭦" : "󰃭"
  // Beside the glyph: the event the bar speaks of, if any. A bar that
  // stands upright has no room for words.
  readonly property string label: {
    if (vertical) return ""
    if (state_ === "now") return strings.t("bar.now").arg(shortened(titled(current)))
    if (state_ === "next") return strings.t("bar.next").arg(clock(next.start)).arg(shortened(titled(next)))
    return ""
  }
  readonly property string words: {
    if (state_ === "now" || state_ === "next") {
      let parts = []
      if (current) parts.push(strings.t("tip.now").arg(clock(current.end)).arg(titled(current)))
      if (next) parts.push(strings.t("tip.next").arg(clock(next.start)).arg(titled(next)))
      return plain(parts.join(strings.t("between")))
    }
    if (state_ === "clear") return strings.t(agenda.length > 0 ? "tip.done" : "tip.free")
    return strings.t("tip." + state_)
  }

  // The card's one line under its title.
  readonly property string summary: {
    if (state_ === "absent" || state_ === "stopped" || state_ === "unlinked") return strings.t("summary." + state_)
    var parts = [agenda.length > 0
      ? strings.tn("summary.today", agenda.length).arg(Commons.I18n.formatNumber(agenda.length))
      : strings.t("summary.free")]
    if (failed > 0) parts.push(strings.tn("summary.failed", failed).arg(Commons.I18n.formatNumber(failed)))
    return parts.join(strings.t("between"))
  }
  // What it says in a sentence when it has no day to show.
  readonly property string advice: {
    if (state_ === "absent" || state_ === "stopped" || state_ === "unlinked") return strings.t("card." + state_)
    return agenda.length === 0 && laterDay === 0 ? strings.t("card.week") : ""
  }
  // The day the card lists, 0 for none, and its name.
  readonly property real listedDay: !fresh || accounts === 0 ? 0 : agenda.length > 0 ? today : laterDay
  readonly property string heading: listedDay === 0 ? "" : listedDay === today ? strings.t("card.today") : dayName(listedDay)
  // Its rows, { time, title, over, on }: at most rowsShown, beginning no
  // later than the first event that is not over yet; earlier counts the ones
  // left out before them, more the ones after.
  readonly property var listed: listedDay === 0 ? [] : listedDay === today ? agenda : during(listedDay)
  readonly property int earlier: {
    var live = 0
    while (live < listed.length && listed[live].end <= now) live++
    return Math.max(0, Math.min(live, listed.length - rowsShown))
  }
  readonly property int more: Math.max(0, listed.length - earlier - rowsShown)
  readonly property var rows: {
    var out = []
    var end = listedDay === 0 ? 0 : dayAfter(listedDay)
    for (let i = earlier; i < listed.length && out.length < rowsShown; i++) {
      const e = listed[i]
      out.push({
        time: e.allDay || (e.start < listedDay && e.end >= end) ? strings.t("card.all day")
          : e.start < listedDay ? strings.t("card.until").arg(clock(e.end))
          : clock(e.start),
        title: titled(e),
        over: e.end <= now,
        on: !e.allDay && e.start <= now && now < e.end
      })
    }
    return out
  }

  // The card, open or not; the shell closes it by close() on a click
  // anywhere else.
  property bool popupOpen: false
  function close() { popupOpen = false }
  onPopupOpenChanged: if (popupOpen) { now = Date.now(); look() }

  // The card's one button. What runs is these words and no others: nothing
  // read from the file is ever part of a command.
  function openApp() {
    popupOpen = false
    if (root.bar) root.bar.run("cloud-calendar open")
  }

  WidgetButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    text: root.label === "" ? root.glyph : root.glyph + " " + root.label
    dimmed: root.state_ === "absent" || root.state_ === "stopped" || root.state_ === "unlinked"
    tooltipText: root.words
    onPressed: function(mouseButton) {
      if (mouseButton === Qt.LeftButton) root.popupOpen = !root.popupOpen
    }
  }

  // The card's content, for whoever looks at it without the popup around it.
  property alias panel: card

  PopupCard {
    id: popup
    anchorItem: root
    bar: root.bar
    owner: root
    open: root.popupOpen
    contentWidth: popup.fittedContentWidth(Style.space(340))
    contentHeight: popup.fittedContentHeight(card.implicitHeight)

    // On a screen too short for everything, the card scrolls.
    Flickable {
      anchors.fill: parent
      contentWidth: width
      contentHeight: card.implicitHeight
      clip: true
      boundsBehavior: Flickable.StopAtBounds
      flickableDirection: Flickable.VerticalFlick
      interactive: contentHeight > height

      Card {
        id: card
        width: parent.width
        widget: root
        words: strings
      }
    }
  }
}
