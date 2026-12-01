// A stand-in for the Omarchy shell's I18n, with what the Cloud Calendar widget uses of it (see ../Ui/BarWidget.qml):
// the locale times and dates are written in, which the shell's own takes from the language picked in Omarchy. Here
// it is CLOUD_CALENDAR_TEST_LOCALE, so that dev/plugin.sh sees a 24-hour and a 12-hour desktop.
pragma Singleton
import QtQuick
import Quickshell

QtObject {
  readonly property string formatLocale: Quickshell.env("CLOUD_CALENDAR_TEST_LOCALE") || "en-GB"
  function formatNumber(value) { return String(value) }
}
