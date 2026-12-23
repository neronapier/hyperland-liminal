import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * Confirms something, or asks for a password.
 */
FilesDialog {
    id: root
    wide: other !== "" ? 500 : 420
    property string action: ""
    property bool danger: false
    property bool password: false
    property string error: ""
    // With this, a third button
    property string other: ""
    signal accepted(string text)
    signal otherChosen()

    function accept() {
        const text = field.text;
        root.close();
        root.accepted(text);
    }

    FilesField {
        id: field
        visible: root.password
        focus: root.password
        Layout.fillWidth: true
        echoMode: TextInput.Password
        placeholderText: Translation.tr("Password")
        invalid: root.error !== ""
        onTextEdited: root.error = ""
        onAccepted: if (text !== "") root.accept()
    }
    StyledText {
        visible: root.error !== ""
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: root.error
        color: Appearance.colors.colError
    }

    buttons: [
        FilesDialogButton {
            main: true
            danger: root.danger
            focus: !root.password && !root.danger
            enabled: !root.password || field.text !== ""
            buttonText: root.action
            onClicked: root.accept()
        },
        FilesDialogButton {
            visible: root.other !== ""
            buttonText: root.other
            onClicked: {
                root.close();
                root.otherChosen();
            }
        },
        FilesDialogButton {
            focus: root.danger
            buttonText: Translation.tr("Cancel")
            onClicked: root.close()
        }
    ]
}
