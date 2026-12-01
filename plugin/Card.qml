// What drops from the bar on a click on Cloud Calendar: a line that sums the
// day up, then today's events in order, each with its time (or "all day")
// and its title on one line; with nothing today, the next day that has
// something. Everything it shows it is handed by the widget (Widget.qml),
// which also runs what its one button asks for.
//
// It shows when and what, never the notes, the place or the people of an
// event, and it changes nothing: Cloud Calendar's own window does that.
//
// A title is someone else's to choose. Every text here is Plain, which never
// reads its words as markup, and what is handed to one of the shell's own
// components goes to a property those show as plain text too (dev/plugin.sh
// checks each text the card ends up holding).
pragma ComponentBehavior: Bound
import QtQuick
import qs.Commons
import qs.Commons as Commons
import qs.Ui

Column {
  id: card

  // The widget: its summary, heading, rows and advice, and openApp.
  required property var widget
  required property var words

  readonly property color ink: Commons.Color.popups.text
  readonly property real faint: 0.6
  readonly property bool quiet: card.widget.state_ === "absent" || card.widget.state_ === "stopped" || card.widget.state_ === "unlinked"

  spacing: Style.space(12)

  component Plain: Text {
    textFormat: Text.PlainText
    color: card.ink
    font.family: Style.font.family
    font.pixelSize: Style.font.body
    elide: Text.ElideRight
    maximumLineCount: 1
  }

  PanelHero {
    width: parent.width
    title: card.words.t("card.title")
    meta: card.widget.summary
    foreground: card.ink
    iconOpacity: card.quiet ? 0.5 : 1
    iconComponent: Component {
      Plain {
        text: card.widget.glyph
        font.pixelSize: Style.font.display
      }
    }
  }

  Column {
    visible: card.widget.rows.length > 0
    width: parent.width
    spacing: Style.space(6)

    PanelSeparator { foreground: card.ink }
    Item { width: 1; height: Style.space(2) }
    PanelSectionHeader {
      width: parent.width
      text: card.widget.heading
      foreground: card.ink
      elide: Text.ElideRight
    }
    Plain {
      visible: card.widget.earlier > 0
      width: parent.width
      text: card.words.t("card.earlier").arg(Commons.I18n.formatNumber(card.widget.earlier))
      font.pixelSize: Style.font.bodySmall
      opacity: card.faint
    }

    Repeater {
      model: card.widget.rows

      delegate: Item {
        id: row
        required property var modelData

        width: card.width
        implicitHeight: Math.max(time.implicitHeight, title.implicitHeight)
        opacity: row.modelData.over ? card.faint : 1

        Plain {
          id: time
          anchors.left: parent.left
          anchors.verticalCenter: parent.verticalCenter
          width: Style.space(84)
          text: row.modelData.time
          opacity: row.modelData.on ? 1 : card.faint
          font.bold: row.modelData.on
        }
        Plain {
          id: title
          anchors.left: time.right
          anchors.leftMargin: Style.space(8)
          anchors.right: parent.right
          anchors.verticalCenter: parent.verticalCenter
          text: row.modelData.title
          font.bold: row.modelData.on
        }
      }
    }

    Plain {
      visible: card.widget.more > 0
      width: parent.width
      text: card.words.t("card.more").arg(Commons.I18n.formatNumber(card.widget.more))
      font.pixelSize: Style.font.bodySmall
      opacity: card.faint
    }
  }

  Plain {
    visible: card.widget.advice !== ""
    width: parent.width
    text: card.widget.advice
    opacity: card.faint
    wrapMode: Text.Wrap
    maximumLineCount: 6
  }

  Button {
    visible: card.widget.state_ !== "absent"
    text: card.words.t("card.open")
    bordered: true
    foreground: card.ink
    onClicked: card.widget.openApp()
  }
}
