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
        x: root.leftPadding
        anchors.verticalCenter: parent.verticalCenter
        width: 20
        height: 20
        radius: 6
        color: root.checked ? Appearance.colors.colPrimary : "transparent"
        border.width: root.visualFocus || !root.checked ? 2 : 0
        border.color: root.visualFocus ? Appearance.colors.colPrimary : Appearance.colors.colOnSurfaceVariant
        MaterialSymbol {
            anchors.centerIn: parent
            visible: root.checked
            text: "check"
            iconSize: 16
            color: Appearance.colors.colOnPrimary
        }
    }
    contentItem: StyledText {
        leftPadding: 20 + root.spacing
        text: root.text
        wrapMode: Text.Wrap
        color: Appearance.colors.colOnSurface
    }
}
