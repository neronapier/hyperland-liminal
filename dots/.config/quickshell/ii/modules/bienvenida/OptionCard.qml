import QtQuick
import QtQuick.Controls
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.instalador

/** A picture to choose with its name below; `preview` fills the picture. */
AbstractButton {
    id: root

    property bool chosen: false
    property alias preview: picture.data

    activeFocusOnTab: true
    focusPolicy: Qt.StrongFocus
    Accessible.role: Accessible.RadioButton
    Accessible.name: text
    Accessible.checked: chosen

    Keys.onReturnPressed: event => { if (!event.isAutoRepeat) root.click() }
    Keys.onEnterPressed: event => { if (!event.isAutoRepeat) root.click() }

    PointingHandInteraction {}

    contentItem: Item {
        Rectangle {
            id: frame
            anchors {
                left: parent.left
                right: parent.right
                top: parent.top
                bottom: label.top
                bottomMargin: 8
            }
            radius: Appearance.rounding.small
            color: "transparent"
            border.width: root.chosen ? 2 : 1
            border.color: root.chosen ? Appearance.colors.colPrimary : root.hovered ? Appearance.colors.colOutline : Appearance.colors.colOutlineVariant

            Item {
                id: picture
                anchors.fill: parent
                anchors.margins: 5
            }
            Rectangle {
                visible: root.chosen
                anchors {
                    right: parent.right
                    bottom: parent.bottom
                    margins: 10
                }
                width: 22
                height: 22
                radius: 11
                color: Appearance.colors.colPrimary
                MaterialSymbol {
                    anchors.centerIn: parent
                    text: "check"
                    iconSize: 16
                    color: Appearance.colors.colOnPrimary
                }
            }
            FocusRing { target: root; radius: frame.radius + gap }
        }
        StyledText {
            id: label
            anchors {
                left: parent.left
                right: parent.right
                bottom: parent.bottom
            }
            horizontalAlignment: Text.AlignHCenter
            elide: Text.ElideRight
            text: root.text
            color: Appearance.colors.colOnSurface
        }
    }
}
