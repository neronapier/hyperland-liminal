pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * Name and format of a new archive.
 */
FilesDialog {
    id: root
    required property var rows
    signal accepted(string name, string format)
    property string format: "zip"
    readonly property var about: ({
        "zip": Translation.tr("Opens on any computer"), "7z": Translation.tr("Takes up less, but needs a program on Windows"),
        "tar.gz": Translation.tr("The usual one on Linux; keeps permissions"), "tar.xz": Translation.tr("Takes up the least; slow to create"),
        "tar.zst": Translation.tr("Very fast; for Linux")
    })
    title: Translation.tr("Compress %1").arg(rows.length === 1 ? `“${rows[0].n}”` : FilesEngine.count(rows.length))

    FilesField {
        id: field
        focus: true
        Layout.fillWidth: true
        text: root.rows.length === 1 ? (root.rows[0].d ? root.rows[0].n : root.rows[0].n.replace(/(.)\.[^.]+$/, "$1")) : Translation.tr("Archive")
        Component.onCompleted: selectAll()
        invalid: text.includes("/")
        onAccepted: root.accept()
    }
    RowLayout {
        spacing: 2
        Repeater {
            model: FilesEngine.formats
            SelectionGroupButton {
                required property string modelData
                required property int index
                buttonText: "." + modelData
                toggled: root.format === modelData
                leftmost: index === 0
                rightmost: index === FilesEngine.formats.length - 1
                onClicked: root.format = modelData
            }
        }
    }
    StyledText {
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: root.about[root.format] ?? ""
        color: Appearance.colors.colOnSurfaceVariant
        font.pixelSize: Appearance.font.pixelSize.smallie
    }

    function accept() {
        if (field.text.trim() === "" || field.invalid) return;
        root.accepted(field.text.trim(), root.format);
        root.close();
    }
    buttons: [
        FilesDialogButton {
            main: true
            enabled: field.text.trim() !== "" && !field.invalid
            buttonText: Translation.tr("Compress")
            onClicked: root.accept()
        },
        FilesDialogButton {
            buttonText: Translation.tr("Cancel")
            onClicked: root.close()
        }
    ]
}
