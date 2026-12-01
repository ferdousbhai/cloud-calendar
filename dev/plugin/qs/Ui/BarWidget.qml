// A stand-in for the Omarchy shell's BarWidget, with what the Cloud Calendar widget uses of it: dev/plugin.sh lints
// and runs the widget against it, where there is no Omarchy shell.
import QtQuick

Item {
  property string moduleName: ""
  property var bar: null
  readonly property bool vertical: false
}
