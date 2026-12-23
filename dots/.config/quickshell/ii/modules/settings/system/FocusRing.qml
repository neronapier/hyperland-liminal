import QtQuick
import qs.modules.common

/** Shows where the keyboard is. */
Rectangle {
    property Item target: parent
    anchors.fill: parent
    anchors.margins: -2
    visible: target.visualFocus ?? target.activeFocus
    color: "transparent"
    border.width: 2
    border.color: Appearance.colors.colPrimary
    z: 10
}
