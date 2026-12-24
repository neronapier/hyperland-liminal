import QtQuick
import QtQuick.Controls
import qs.modules.common
import qs.modules.common.widgets

/**
 * Check box with its text.
 */
CheckBox {
    id: root
    padding: 4
    spacing: 10
    indicator: Rectangle {
        x: root.mirrored ? root.width - width - root.rightPadding : root.leftPadding
        anchors.verticalCenter: parent.verticalCenter
        width: 20
        height: 20
        radius: 6
        color: root.checked ? Appearance.colors.colPrimary : "transparent"
        border.width: root.checked ? 0 : 2
        border.color: Appearance.colors.colOnSurfaceVariant
        Rectangle {
            anchors.fill: parent
            anchors.margins: -4
            visible: root.visualFocus
            radius: parent.radius + 4
            color: "transparent"
            border.width: 2
            border.color: Appearance.colors.colPrimary
        }
        MaterialSymbol {
            anchors.centerIn: parent
            visible: root.checked
            text: "check"
            iconSize: 16
            color: Appearance.colors.colOnPrimary
        }
    }
    contentItem: StyledText {
        leftPadding: root.mirrored ? 0 : 20 + root.spacing
        rightPadding: root.mirrored ? 20 + root.spacing : 0
        text: root.text
        wrapMode: Text.Wrap
        color: Appearance.colors.colOnSurface
    }
}
