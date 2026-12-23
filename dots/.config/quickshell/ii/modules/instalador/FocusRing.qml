import QtQuick
import qs.modules.common

/** Shows where the keyboard is; only when it is being used. */
Rectangle {
    required property Item target
    property real gap: 3
    anchors.fill: parent
    anchors.margins: -gap
    radius: gap + 12
    visible: target.visualFocus ?? target.activeFocus
    color: "transparent"
    border.width: 2
    border.color: Appearance.colors.colPrimary
}
