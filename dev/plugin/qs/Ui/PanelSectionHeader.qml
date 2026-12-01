// A stand-in for the Omarchy shell's PanelSectionHeader (see BarWidget.qml): a text that is never read as markup.
import QtQuick

Text {
  property color foreground: "white"
  textFormat: Text.PlainText
  color: foreground
}
