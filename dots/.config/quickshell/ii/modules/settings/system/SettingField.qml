import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** A text box with its name above and, if something is wrong, why below. */
ColumnLayout {
    id: root
    property string label
    property string hint
    property string problem
    property bool secret: false
    property alias text: input.text
    property alias placeholder: input.placeholderText
    property alias input: input
    property bool revealed: false

    signal accepted()

    function focusInput() {
        input.forceActiveFocus();
        input.selectAll();
    }

    Layout.fillWidth: true
    spacing: 5

    StyledText {
        visible: root.label.length > 0
        text: root.label
        font.pixelSize: Appearance.font.pixelSize.smallie
        color: Appearance.colors.colOnSurfaceVariant
    }
    TextField {
        id: input
        Layout.fillWidth: true
        horizontalAlignment: TextInput.AlignLeft
        implicitHeight: 40
        leftPadding: root.secret && Translation.rightToLeft ? 46 : 14
        rightPadding: root.secret && !Translation.rightToLeft ? 46 : 14
        echoMode: root.secret && !root.revealed ? TextInput.Password : TextInput.Normal
        inputMethodHints: root.secret ? Qt.ImhSensitiveData | Qt.ImhNoPredictiveText : Qt.ImhNone
        color: Appearance.colors.colOnSurface
        placeholderTextColor: Appearance.colors.colOnSurfaceVariant
        selectionColor: Appearance.colors.colSecondaryContainer
        selectedTextColor: Appearance.colors.colOnSecondaryContainer
        selectByMouse: true
        opacity: enabled ? 1 : 0.5
        font {
            family: Appearance.font.family.main
            pixelSize: Appearance.font.pixelSize.small
            variableAxes: Appearance.font.variableAxes.main
        }
        Accessible.name: root.label || root.placeholder
        // Qt gives no name to those of passwords
        Accessible.description: [root.secret && !root.revealed ? root.label : "", root.problem].filter(t => t.length > 0).join(". ")
        onAccepted: root.accepted()
        background: Rectangle {
            radius: Appearance.rounding.small
            color: Appearance.colors.colSurfaceContainerLow
            border.width: input.activeFocus || root.problem.length > 0 ? 2 : 1
            border.color: root.problem.length > 0 ? Appearance.colors.colError : input.activeFocus ? Appearance.colors.colPrimary : Appearance.colors.colOutline
        }
        HoverHandler { cursorShape: Qt.IBeamCursor }
        SettingButton {
            visible: root.secret
            // Between a password and its repetition it would only be in the way.
            activeFocusOnTab: false
            focusPolicy: Qt.NoFocus
            anchors { right: parent.right; rightMargin: 3; verticalCenter: parent.verticalCenter }
            implicitWidth: 34
            implicitHeight: 34
            symbol: root.revealed ? "visibility_off" : "visibility"
            tip: root.revealed ? Translation.tr("Hide password") : Translation.tr("Show password")
            onClicked: root.revealed = !root.revealed
        }
    }
    StyledText {
        Layout.fillWidth: true
        visible: text.length > 0
        text: root.problem.length > 0 ? root.problem : root.hint
        wrapMode: Text.Wrap
        font.pixelSize: Appearance.font.pixelSize.smallie
        color: root.problem.length > 0 ? Appearance.colors.colError : Appearance.colors.colOnSurfaceVariant
    }
}
