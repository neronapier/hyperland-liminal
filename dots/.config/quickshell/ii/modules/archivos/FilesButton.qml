import QtQuick
import QtQuick.Controls
import qs.modules.common
import qs.modules.common.widgets

/**
 * Button with only an icon, for the toolbars.
 */
RippleButton {
    id: root
    property string symbol
    property string tip: ""
    property real iconSize: 20
    property bool fill: toggled
    implicitWidth: 36
    implicitHeight: 36
    padding: 0
    buttonRadius: Appearance.rounding.full
    pointingHandCursor: false
    focusPolicy: Qt.TabFocus
    Accessible.name: tip
    Keys.onReturnPressed: click()
    Keys.onEnterPressed: click()
    colBackgroundToggled: Appearance.colors.colSecondaryContainer
    colBackgroundToggledHover: Appearance.colors.colSecondaryContainerHover
    colRippleToggled: Appearance.colors.colSecondaryContainerActive
    contentItem: Item {
        MaterialSymbol {
            anchors.centerIn: parent
            text: root.symbol
            iconSize: root.iconSize
            fill: root.fill ? 1 : 0
            color: root.toggled ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnLayer1
        }
    }
    Rectangle {
        anchors.fill: parent
        visible: root.visualFocus
        radius: height / 2
        color: "transparent"
        border.width: 2
        border.color: Appearance.colors.colPrimary
    }
    ToolTip {
        id: tooltip
        visible: root.tip !== "" && root.hovered && !root.down
        delay: 500
        verticalPadding: 5
        horizontalPadding: 10
        background: null
        contentItem: StyledToolTipContent {
            text: root.tip
            shown: tooltip.visible
            horizontalPadding: 10
            verticalPadding: 5
        }
    }
}
