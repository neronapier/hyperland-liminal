import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/** Text field. With `secret`, a button shows what has been typed. */
TextField {
    id: root
    horizontalAlignment: LayoutMirroring.enabled ? Text.AlignLeft : undefined // Empty, Qt puts it at the left
    Accessible.name: root.placeholderText

    property bool secret: false
    property bool shown: false
    property bool wrong: false

    implicitHeight: 40
    implicitWidth: 260
    leftPadding: secret && Translation.rightToLeft ? 42 : 14
    rightPadding: secret && !Translation.rightToLeft ? 42 : 14
    verticalAlignment: Text.AlignVCenter
    echoMode: secret && !shown ? TextInput.Password : TextInput.Normal
    inputMethodHints: secret ? Qt.ImhSensitiveData | Qt.ImhNoPredictiveText : Qt.ImhNone
    selectByMouse: true
    activeFocusOnTab: true

    color: Appearance.colors.colOnSurface
    placeholderTextColor: Appearance.colors.colOnSurfaceVariant
    selectedTextColor: Appearance.colors.colOnPrimary
    selectionColor: Appearance.colors.colPrimary
    renderType: Text.NativeRendering
    font {
        family: Appearance.font.family.main
        pixelSize: Appearance.font.pixelSize.small
        variableAxes: Appearance.font.variableAxes.main
    }

    background: Rectangle {
        radius: Appearance.rounding.small
        color: Appearance.colors.colLayer2
        border.width: root.activeFocus ? 2 : 1
        border.color: root.activeFocus ? Appearance.colors.colPrimary : root.hovered ? Appearance.colors.colOnSurfaceVariant : Appearance.colors.colOutline
    }

    ToolButton {
        visible: root.secret
        anchors.right: parent.right
        anchors.rightMargin: 4
        anchors.verticalCenter: parent.verticalCenter
        width: 32
        height: 32
        focusPolicy: Qt.NoFocus
        Accessible.name: tip.text
        onClicked: root.shown = !root.shown
        background: Rectangle {
            radius: Appearance.rounding.verysmall
            color: Appearance.colors.colLayer2Hover
            visible: parent.hovered
        }
        contentItem: MaterialSymbol {
            text: root.shown ? "visibility_off" : "visibility"
            iconSize: 20
            color: Appearance.colors.colOnSurfaceVariant
            horizontalAlignment: Text.AlignHCenter
        }
        PointingHandInteraction {}
        StyledToolTip {
            id: tip
            text: root.shown ? Translation.tr("Hide password") : Translation.tr("Show password")
        }
    }
}
