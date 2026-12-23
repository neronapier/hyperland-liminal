import QtQuick
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions

/**
 * Button of a dialog. `main` is filled and `danger` goes in red.
 */
DialogButton {
    id: root
    property bool main: false
    property bool danger: false
    focusPolicy: Qt.StrongFocus
    pointingHandCursor: false
    implicitHeight: 38
    padding: 18
    Accessible.name: buttonText
    colBackground: main ? (danger ? Appearance.colors.colError : Appearance.colors.colPrimary) : ColorUtils.transparentize(Appearance.colors.colLayer3Hover, 1)
    colBackgroundHover: main ? (danger ? Appearance.colors.colErrorHover : Appearance.colors.colPrimaryHover) : Appearance.colors.colLayer3Hover
    colRipple: main ? (danger ? Appearance.colors.colErrorActive : Appearance.colors.colPrimaryActive) : Appearance.colors.colLayer3Active
    colEnabled: main ? (danger ? Appearance.colors.colOnError : Appearance.colors.colOnPrimary) : danger ? Appearance.colors.colError : Appearance.colors.colPrimary
    Keys.onReturnPressed: click()
    Keys.onEnterPressed: click()
    Rectangle {
        anchors.fill: parent
        anchors.margins: root.main ? -3 : 0
        // Also when the dialog has just opened: it says what Enter will press
        visible: root.activeFocus && root.focusReason !== Qt.MouseFocusReason
        radius: height / 2
        color: "transparent"
        border.width: 2
        border.color: root.danger ? Appearance.colors.colError : Appearance.colors.colPrimary
    }
}
