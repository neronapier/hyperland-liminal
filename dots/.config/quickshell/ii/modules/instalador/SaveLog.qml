pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system

/** Keeps the log in a USB drive, without private data: when the computer is turned off, it is gone. */
ColumnLayout {
    id: root
    /** The disk that was being written, where it can't be saved. */
    property string disk
    property string savedIn
    property string savedAs
    property bool out: false
    property string error
    readonly property var drives: list.result ?? []
    readonly property var not: root.disk.length > 0 ? ["--not", root.disk] : []

    function look() {
        if (root.visible && !list.busy)
            list.ask(["liminal", "system", "encryption", "drives", ...root.not]);
    }
    onVisibleChanged: root.look()
    Component.onCompleted: root.look()

    spacing: 6

    SystemCommand { id: list }
    SystemCommand {
        id: save
        onDone: result => {
            root.savedIn = result?.name || Translation.tr("USB drive");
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
        running: root.visible && root.savedIn === "" && !save.busy
        onTriggered: root.look()
    }

    RowLayout {
        visible: root.savedIn !== "" || root.drives.length === 0
        Layout.fillWidth: true
        Layout.minimumHeight: 38
        spacing: 10
        MaterialSymbol {
            text: root.savedIn ? "check_circle" : "usb"
            fill: root.savedIn ? 1 : 0
            iconSize: 22
            color: root.savedIn ? Appearance.colors.colPrimary : Appearance.colors.colOnSurfaceVariant
        }
        StyledText {
            Layout.fillWidth: true
            text: root.savedIn ? (root.out ? Translation.tr("The log is in %1, as «%2». You can take the drive out.") : Translation.tr("The log is in %1, as «%2»")).arg(root.savedIn).arg(root.savedAs)
                : Translation.tr("To ask for help with this log, connect a USB drive and save it there. It is lost when the computer is turned off.")
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: root.savedIn ? Appearance.colors.colOnSurface : Appearance.colors.colOnSurfaceVariant
        }
    }
    Repeater {
        model: ScriptModel { values: root.savedIn ? [] : root.drives; objectProp: "id" }
        RowLayout {
            id: drive
            required property var modelData
            Layout.fillWidth: true
            Layout.minimumHeight: 38
            spacing: 10
            MaterialSymbol {
                text: "usb"
                iconSize: 22
                color: Appearance.colors.colOnSurfaceVariant
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 0
                StyledText {
                    Layout.fillWidth: true
                    text: drive.modelData.name || drive.modelData.model || Translation.tr("USB drive")
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    color: Appearance.colors.colOnSurface
                }
                StyledText {
                    Layout.fillWidth: true
                    text: Translation.tr("The log is saved without your name, passwords or addresses")
                    wrapMode: Text.Wrap
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    color: Appearance.colors.colOnSurfaceVariant
                }
            }
            ActionButton {
                symbol: "save"
                enabled: !save.busy
                buttonText: save.busy ? Translation.tr("Saving…") : Translation.tr("Save to a USB drive")
                onClicked: save.ask(["liminal", "system", "report", "setup", drive.modelData.id, ...root.not], JSON.stringify({ words: [Setup.fullName, Setup.user, Setup.hostname, Repair.report?.computer ?? ""] }))
            }
        }
    }
    Hint {
        Layout.fillWidth: true
        kind: "warn"
        text: root.error
        textColor: Appearance.colors.colOnSurface
    }
}
