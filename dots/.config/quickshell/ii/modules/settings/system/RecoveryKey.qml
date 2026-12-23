pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/**
 * The recovery key of the disk, with its code and the USB drives where it can be kept. The settings and the installer show it.
 * It cannot be selected or copied: the clipboard keeps its history in the disk.
 */
ColumnLayout {
    id: root
    property string key
    property string computer
    /** The disk that is being installed, where it can't be saved. */
    property string disk
    property string savedIn
    property string savedAs
    property bool out: false
    property string error

    readonly property var words: root.key.split("-")
    readonly property var drives: list.result ?? []
    readonly property var not: root.disk.length > 0 ? ["--not", root.disk] : []

    function look() {
        if (root.visible && root.key.length > 0 && !list.busy) list.ask(["liminal", "system", "encryption", "drives", ...root.not]);
    }
    function reset() {
        root.savedIn = root.savedAs = root.error = "";
        qr.result = null;
        if (root.key.length > 0) qr.ask(["liminal", "system", "encryption", "qr"], root.key);
        root.look();
    }
    onKeyChanged: root.reset()
    Component.onCompleted: root.reset()

    spacing: 16

    SystemCommand { id: qr }
    SystemCommand { id: list }
    SystemCommand {
        id: save
        property string drive
        onDone: result => {
            root.savedIn = save.drive;
            root.savedAs = result?.file ?? "";
            root.out = result?.out ?? false;
            root.error = "";
        }
        onFailed: error => root.error = error
    }
    // A USB drive that is plugged in now shows up on its own.
    Timer {
        interval: 2500
        repeat: true
        running: root.visible && root.key.length > 0 && !save.busy
        onTriggered: root.look()
    }

    RowLayout {
        Layout.fillWidth: true
        spacing: 20
        QrCode {
            Layout.alignment: Qt.AlignTop
            implicitWidth: 156
            implicitHeight: 156
            rows: qr.result?.rows ?? []
            Accessible.role: Accessible.Graphic
            Accessible.name: Translation.tr("QR code of the recovery key")
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 10
            Rectangle {
                Layout.fillWidth: true
                implicitHeight: grid.implicitHeight + 28
                radius: Appearance.rounding.small
                color: Appearance.colors.colSurfaceContainerLow
                border.width: 1
                border.color: Appearance.colors.colOutlineVariant
                Accessible.role: Accessible.StaticText
                Accessible.name: root.key
                GridLayout {
                    id: grid
                    anchors.centerIn: parent
                    columns: 2
                    columnSpacing: 0
                    rowSpacing: 4
                    Repeater {
                        model: root.words
                        StyledText {
                            required property string modelData
                            required property int index
                            text: index < root.words.length - 1 ? `${modelData}-` : modelData
                            textFormat: Text.PlainText
                            font.family: Appearance.font.family.monospace
                            font.pixelSize: Appearance.font.pixelSize.larger
                            font.letterSpacing: 1
                            color: Appearance.colors.colOnSurface
                        }
                    }
                }
            }
            StyledText {
                Layout.fillWidth: true
                text: Translation.tr("Write it down line by line, dashes included.")
                wrapMode: Text.Wrap
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
    }

    ColumnLayout {
        Layout.fillWidth: true
        spacing: 6
        RowLayout {
            visible: root.drives.length === 0 && root.savedIn.length === 0
            Layout.fillWidth: true
            Layout.minimumHeight: 36
            spacing: 10
            MaterialSymbol {
                text: "usb"
                iconSize: 22
                color: Appearance.colors.colOnSurfaceVariant
            }
            StyledText {
                Layout.fillWidth: true
                text: Translation.tr("To save it in a file, connect a USB drive")
                wrapMode: Text.Wrap
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        Repeater {
            model: ScriptModel { values: root.drives; objectProp: "id" }
            RowLayout {
                id: drive
                required property var modelData
                readonly property bool saved: root.savedIn === modelData.id
                readonly property string name: modelData.name || modelData.model || Translation.tr("USB drive")
                Layout.fillWidth: true
                Layout.minimumHeight: 36
                spacing: 10
                MaterialSymbol {
                    text: drive.saved ? "check_circle" : "usb"
                    fill: drive.saved ? 1 : 0
                    iconSize: 22
                    color: drive.saved ? Appearance.colors.colPrimary : Appearance.colors.colOnSurfaceVariant
                }
                StyledText {
                    Layout.fillWidth: true
                    text: !drive.saved ? drive.name
                        : root.out ? Translation.tr("Saved in %1 as «%2». You can take it out.").arg(drive.name).arg(root.savedAs)
                        : Translation.tr("Saved in %1 as «%2»").arg(drive.name).arg(root.savedAs)
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    color: Appearance.colors.colOnSurface
                }
                SettingButton {
                    visible: !drive.saved
                    symbol: "save"
                    buttonText: Translation.tr("Save here")
                    enabled: !save.busy
                    onClicked: {
                        save.drive = drive.modelData.id;
                        save.ask(["liminal", "system", "encryption", "save", drive.modelData.id, ...root.not], JSON.stringify({ key: root.key, computer: root.computer }));
                    }
                }
            }
        }
        SettingNotice {
            error: true
            text: root.error
        }
    }
}
