import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

/** Checkbox with its text and, if there is one, an explanation below. */
CheckBox {
    id: root

    property string detail: ""
    property string trailing: ""

    padding: 6
    leftPadding: 8
    rightPadding: 8
    spacing: 0
    activeFocusOnTab: true
    focusPolicy: Qt.StrongFocus
    opacity: enabled ? 1 : 0.55
    Accessible.name: text
    Accessible.description: detail

    PointingHandInteraction {}
    FocusRing { target: root; gap: 0 }

    background: Rectangle {
        radius: Appearance.rounding.small
        color: Appearance.colors.colLayer1Hover
        opacity: root.hovered ? 1 : 0
    }
    indicator: null

    contentItem: RowLayout {
        spacing: 12
        Rectangle {
            Layout.alignment: Qt.AlignVCenter
            implicitWidth: 20
            implicitHeight: 20
            radius: 6
            color: root.checked ? Appearance.colors.colPrimary : "transparent"
            border.width: 2
            border.color: root.checked ? Appearance.colors.colPrimary : Appearance.colors.colOnSurfaceVariant
            MaterialSymbol {
                anchors.centerIn: parent
                visible: root.checked
                text: "check"
                iconSize: 16
                font.weight: Font.Bold
                color: Appearance.colors.colOnPrimary
            }
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 1
            StyledText {
                Layout.fillWidth: true
                text: root.text
                color: Appearance.colors.colOnSurface
                wrapMode: Text.Wrap
            }
            StyledText {
                Layout.fillWidth: true
                visible: root.detail !== ""
                text: root.detail
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
                wrapMode: Text.Wrap
            }
        }
        StyledText {
            visible: root.trailing !== ""
            text: root.trailing
            font.pixelSize: Appearance.font.pixelSize.smallie
            color: Appearance.colors.colOnSurfaceVariant
        }
    }
}
