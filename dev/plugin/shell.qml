// The shell dev/plugin.sh runs the widget in. It says how the widget stands, whether it is dimmed and whether its
// timer is waiting, what the bar reads and what its tooltip reads, each time any of them changes ("standing: …");
// every text the card holds, in the order it is read, each time that changes ("card: …"); and each command the
// widget hands the bar to run ("ran: …"). A text the card would read as markup is said as RICH(…), which the script
// takes for a failure.
//
// The script speaks to it through a file, cloud-calendar-test in the runtime directory: "look" has the widget look
// again as opening the card does, and "click <text>" clicks the button that reads so.
import QtQuick
import Quickshell
import Quickshell.Io
import "plugin"

ShellRoot {
  id: shell

  // What the widget uses of the bar. Only beside the stand-ins: the shell's own WidgetButton asks a bar for more.
  QtObject {
    id: bar
    function run(command) { console.log("ran: " + command) }
  }

  Widget {
    id: widget
    bar: Quickshell.env("CLOUD_CALENDAR_TEST_BAR") === "1" ? bar : null
    // its button, among the things it watches with
    readonly property var button: {
      for (let i = 0; i < children.length; i++) if (children[i].tooltipText !== undefined) return children[i]
      return null
    }
    readonly property string shown_: state_ + (button.dimmed ? " dim" : "") + (ticking ? " waiting" : "") + " | " + button.text + " | " + button.tooltipText
    onShown_Changed: console.log("standing: " + shown_)
    Component.onCompleted: console.log("standing: " + shown_)
  }

  // An icon is a glyph of the icon font, and says nothing here.
  function glyphs(text) { return /^[-\u{F0000}-\u{10FFFF}\s]+$/u.test(text) }

  // Every text under item that is shown, as it reads.
  function texts(item, out) {
    for (let i = 0; i < item.children.length; i++) {
      var child = item.children[i]
      if (!child.visible) continue
      if (child instanceof Text && child.text !== "" && !shell.glyphs(child.text))
        out.push(child.textFormat === Text.PlainText ? child.text : "RICH(" + child.text + ")")
      shell.texts(child, out)
    }
    return out
  }

  // The first shown thing under item that reads label and can be clicked: a button, or a row with a mouse area
  // beside its text.
  function click(item, label) {
    for (let i = 0; i < item.children.length; i++) {
      var child = item.children[i]
      if (!child.visible) continue
      if (child.text === label) {
        if (typeof child.clicked === "function") { child.clicked(); return true }
        for (let j = 0; j < item.children.length; j++)
          if (item.children[j] instanceof MouseArea) { item.children[j].clicked(null); return true }
      }
      if (shell.click(child, label)) return true
    }
    return false
  }

  property string card: ""
  onCardChanged: console.log("card: " + card)
  // Here, not in the widget, which has no timer that repeats.
  Timer {
    interval: 100
    repeat: true
    running: true
    onTriggered: shell.card = shell.texts(widget.panel, []).join(" | ")
  }

  FileView {
    id: asked
    path: Quickshell.env("XDG_RUNTIME_DIR") + "/cloud-calendar-test"
    watchChanges: true
    printErrors: false
    onFileChanged: reload()
    onLoaded: {
      var what = asked.text().trim()
      if (what === "look") { widget.now = Date.now(); widget.look() }
      else if (what.indexOf("click ") === 0 && !shell.click(widget.panel, what.slice(6))) console.log("ran: nothing reads " + what.slice(6))
    }
  }
}
