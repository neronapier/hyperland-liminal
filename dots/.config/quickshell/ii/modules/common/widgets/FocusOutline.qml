import QtQuick
import qs.modules.common

/** Where the keyboard is: only after moving with Tab, never after a click. */
Rectangle {
    property Item target: parent
    property real gap: 2
    anchors.fill: parent
    anchors.margins: -gap
    visible: target?.visualFocus ?? false
    radius: height / 2
    color: "transparent"
    border.width: 2
    border.color: Appearance.colors.colPrimary
    z: 10
}
