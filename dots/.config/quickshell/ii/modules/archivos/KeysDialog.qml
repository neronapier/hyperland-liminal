pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * List of the keyboard shortcuts.
 */
FilesDialog {
    id: root
    wide: 720
    title: Translation.tr("Keyboard shortcuts")
    readonly property var keys: [
        [`Alt+${Mirror.backKey}  Alt+${Mirror.forwardKey}`, Translation.tr("Back and forward")], ["Alt+↑", Translation.tr("Up one folder")],
        ["Ctrl+L", Translation.tr("Write a path")], ["Ctrl+F", Translation.tr("Filter and search")],
        ["Ctrl+T  Ctrl+W", Translation.tr("Open and close a tab")], ["Ctrl+Tab", Translation.tr("Next tab")],
        ["Ctrl+N", Translation.tr("New window")], ["Ctrl+1  Ctrl+2", Translation.tr("Tiles or list")],
        ["Ctrl++  Ctrl+-", Translation.tr("Size of the icons")], ["Ctrl+H", Translation.tr("Show hidden files")],
        [Translation.tr("Space"), Translation.tr("Preview")], ["Ctrl+A", Translation.tr("Select all")],
        ["Ctrl+C  Ctrl+X  Ctrl+V", Translation.tr("Copy, cut and paste")], ["Ctrl+D", Translation.tr("Duplicate")],
        ["F2", Translation.tr("Rename")], [Translation.tr("Del"), Translation.tr("Move to trash")],
        [Translation.tr("Shift") + "+" + Translation.tr("Del"), Translation.tr("Delete permanently")], ["Ctrl+Z  Ctrl+Y", Translation.tr("Undo and redo")],
        ["Ctrl+Shift+N", Translation.tr("New folder")], ["Ctrl+Shift+C", Translation.tr("Copy path")],
        ["F4", Translation.tr("Open a terminal here")], ["Alt+" + Translation.tr("Enter"), Translation.tr("Properties")]
    ]
    GridLayout {
        Layout.fillWidth: true
        columns: root.width > 560 ? 2 : 1
        columnSpacing: 32
        rowSpacing: 10
        Repeater {
            model: root.keys
            RowLayout {
                id: line
                required property var modelData
                Layout.fillWidth: true
                Layout.preferredWidth: 1
                Layout.preferredHeight: 20
                spacing: 10
                StyledText {
                    Layout.fillWidth: true
                    text: line.modelData[1]
                    elide: Text.ElideRight
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    color: Appearance.colors.colOnSurface
                }
                StyledText {
                    text: line.modelData[0]
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    font.weight: Font.DemiBold
                    color: Appearance.colors.colPrimary
                }
            }
        }
    }
    buttons: FilesDialogButton {
        main: true
        focus: true
        buttonText: Translation.tr("Close")
        onClicked: root.close()
    }
}
