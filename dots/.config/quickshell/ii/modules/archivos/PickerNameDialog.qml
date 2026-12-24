import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common

/**
 * Asks how a new folder is called.
 */
FilesDialog {
    id: root
    title: Translation.tr("New folder")
    signal accepted(string name)

    function accept() {
        const name = field.text;
        if (name.trim() === "") return;
        root.close();
        root.accepted(name);
    }

    FilesField {
        id: field
        focus: true
        Layout.fillWidth: true
        Accessible.name: Translation.tr("Name")
        text: Translation.tr("New folder")
        onAccepted: root.accept()
        Component.onCompleted: selectAll()
    }

    buttons: [
        FilesDialogButton {
            main: true
            enabled: field.text.trim() !== ""
            buttonText: Translation.tr("Create")
            onClicked: root.accept()
        },
        FilesDialogButton {
            buttonText: Translation.tr("Cancel")
            onClicked: root.close()
        }
    ]
}
