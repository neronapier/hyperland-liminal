import QtQuick
import QtQuick.Controls
import qs.modules.common
import qs.modules.common.widgets

/**
 * One line of text to write in.
 */
TextField {
    id: root
    property bool invalid: false
    implicitHeight: 38
    leftPadding: 12
    rightPadding: 12
    topPadding: 0
    bottomPadding: 0
    verticalAlignment: TextInput.AlignVCenter
    horizontalAlignment: TextInput.AlignLeft
    color: Appearance.colors.colOnLayer2
    placeholderTextColor: Appearance.colors.colSubtext
    selectedTextColor: Appearance.colors.colOnPrimary
    selectionColor: Appearance.colors.colPrimary
    renderType: Text.NativeRendering
    selectByMouse: true
    font {
        family: Appearance.font.family.main
        pixelSize: Appearance.font.pixelSize.small
        variableAxes: Appearance.font.variableAxes.main
    }
    background: Rectangle {
        radius: Appearance.rounding.small
        color: Appearance.m3colors.m3surfaceContainerHighest
        border.width: root.activeFocus || root.invalid ? 2 : 0
        border.color: root.invalid ? Appearance.colors.colError : Appearance.colors.colPrimary
    }
}
