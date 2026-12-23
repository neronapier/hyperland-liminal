pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Storage")
    loading: !status.loaded && status.error.length === 0
    errorSource: change
    error: status.error || usage.error || encryption.error
    onErrorClosed: change.error = status.error = usage.error = encryption.error = ""

    readonly property var names: ({
        apps: Translation.tr("System and applications"),
        documents: Translation.tr("Documents"),
        downloads: Translation.tr("Downloads"),
        pictures: Translation.tr("Pictures"),
        music: Translation.tr("Music"),
        videos: Translation.tr("Videos"),
        home: Translation.tr("The rest of your folder"),
        cache: Translation.tr("Cache"),
        trash: Translation.tr("Trash"),
        packages: Translation.tr("Downloaded packages")
    })
    readonly property var icons: ({ apps: "apps", documents: "description", downloads: "download", pictures: "image", music: "music_note", videos: "movie", home: "home", cache: "cached", trash: "delete", packages: "package_2" })
    readonly property var cleaning: [
        { what: "trash", name: Translation.tr("Empty the trash"), text: Translation.tr("What you have deleted. It cannot be recovered.") },
        { what: "cache", name: Translation.tr("Old temporary files"), text: Translation.tr("Those that no program has used for 30 days") },
        { what: "thumbnails", name: Translation.tr("Thumbnails"), text: Translation.tr("They are created again when opening each folder") },
        { what: "packages", name: Translation.tr("Old packages"), text: Translation.tr("Previous versions of programs. The current ones are kept.") }
    ]
    readonly property var parts: (usage.result?.parts ?? []).filter(p => p.size > 0).sort((a, b) => b.size - a.size)

    function size(bytes: real): string {
        const units = ["B", "KB", "MB", "GB", "TB"];
        let i = 0;
        while (bytes >= 1000 && i < 4) {
            bytes /= 1000;
            i++;
        }
        return `${bytes.toLocaleString(Qt.locale(), "f", i < 2 || bytes >= 100 ? 0 : 1)} ${units[i]}`;
    }
    function refresh() {
        status.ask(["liminal", "system", "storage"]);
        usage.ask(["liminal", "system", "storage", "usage"]);
    }
    Component.onCompleted: {
        refresh();
        encryption.ask(["liminal", "system", "encryption"]);
    }
    property string encryptionNotice
    function encryptionError(error: string): string {
        if (error.toLowerCase().includes("wrong-key")) return Translation.tr("That password does not open the disk. The recovery key also works.");
        if (error.toLowerCase().includes("busy")) return Translation.tr("Another change is being made. Wait a moment.");
        return error;
    }
    SystemCommand { id: encryption }
    SystemCommand { id: status }
    SystemCommand { id: usage }
    SystemCommand {
        id: change
        onDone: root.refresh()
        onFailed: root.refresh()
    }

    SettingGroup {
        section: "disks"
        title: Translation.tr("Disks")
        Repeater {
            model: ScriptModel { values: (status.result ?? []).filter(d => !d.boot); objectProp: "device" }
            SettingRow {
                id: disk
                required property var modelData
                readonly property real used: 1 - modelData.free / modelData.total
                icon: "hard_drive"
                title: modelData.path === "/" ? Translation.tr("System disk") : modelData.label || modelData.path
                subtitle: Translation.tr("%1 free of %2").arg(root.size(modelData.free)).arg(root.size(modelData.total))
                below: [
                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: 10
                        radius: 5
                        color: Appearance.colors.colSurfaceContainerHighest
                        Rectangle {
                            width: Math.max(parent.height, parent.width * disk.used)
                            height: parent.height
                            radius: 5
                            color: disk.used > 0.9 ? Appearance.colors.colError : Appearance.colors.colPrimary
                        }
                    },
                    StyledText {
                        visible: disk.used > 0.9
                        Layout.fillWidth: true
                        text: Translation.tr("There is little space left")
                        color: Appearance.colors.colError
                    }
                ]
            }
        }
    }

    SettingGroup {
        section: "encryption"
        visible: encryption.result?.encrypted ?? false
        title: Translation.tr("Disk encryption")
        SettingRow {
            icon: "password"
            title: Translation.tr("Disk password")
            subtitle: Translation.tr("It is asked every time the computer starts")
            SettingButton {
                buttonText: Translation.tr("Change")
                onClicked: passwordDialog.open()
            }
        }
        SettingRow {
            readonly property real since: encryption.result?.since ?? 0
            icon: "key"
            title: Translation.tr("Recovery key")
            subtitle: !encryption.result?.recovery ? Translation.tr("There is none. If you forget the password, everything on the disk is lost.")
                : since > 0 ? Translation.tr("Created on %1. It opens the disk if you forget the password.").arg(new Date(since * 1000).toLocaleDateString(Qt.locale(), Locale.LongFormat))
                : Translation.tr("There is one. It opens the disk if you forget the password.")
            SettingButton {
                buttonText: encryption.result?.recovery ? Translation.tr("Create another") : Translation.tr("Create")
                onClicked: recoveryDialog.open()
            }
        }
        SettingNotice {
            Layout.margins: 8
            icon: "check_circle"
            text: root.encryptionNotice
            SettingButton {
                symbol: "close"
                tip: Translation.tr("Close")
                colText: Appearance.colors.colOnSecondaryContainer
                onClicked: root.encryptionNotice = ""
            }
        }
    }

    SettingGroup {
        section: "clean"
        title: Translation.tr("Free up space")
        Repeater {
            model: root.cleaning
            SettingRow {
                id: clean
                required property var modelData
                readonly property real bytes: usage.result?.clean?.[modelData.what] ?? 0
                icon: root.icons[modelData.what] ?? "photo_library"
                title: modelData.name
                subtitle: modelData.text
                StyledText {
                    text: usage.result ? root.size(clean.bytes) : "…"
                    font.features: ({ "tnum": 1 })
                    color: Appearance.colors.colOnSurfaceVariant
                }
                SettingButton {
                    buttonText: Translation.tr("Clean")
                    enabled: clean.bytes > 0 && !change.busy && !usage.busy
                    onClicked: modelData.what === "trash" ? emptying.open() : change.ask(["liminal", "system", "storage", "clean", clean.modelData.what])
                }
            }
        }
    }

    SettingGroup {
        title: Translation.tr("What takes up the space")
        StyledText {
            visible: !usage.loaded
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("Calculating…")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel { values: root.parts; objectProp: "name" }
            SettingRow {
                id: part
                required property var modelData
                icon: root.icons[modelData.name]
                title: root.names[modelData.name]
                clickable: !!modelData.path
                arrowSpace: true
                onClicked: Qt.openUrlExternally(`file://${encodeURI(modelData.path)}`)
                Rectangle {
                    Layout.preferredWidth: 160
                    implicitHeight: 6
                    radius: 3
                    color: Appearance.colors.colSurfaceContainerHighest
                    Rectangle {
                        width: Math.max(parent.height, parent.width * part.modelData.size / root.parts[0].size)
                        height: parent.height
                        radius: 3
                        color: Appearance.colors.colPrimary
                    }
                }
                StyledText {
                    Layout.preferredWidth: 76
                    horizontalAlignment: Text.AlignRight
                    text: root.size(part.modelData.size)
                    font.features: ({ "tnum": 1 })
                    color: Appearance.colors.colOnSurfaceVariant
                }
            }
        }
    }

    DiskPasswordDialog {
        id: passwordDialog
        explain: root.encryptionError
        onChanged: others => root.encryptionNotice = others > 0 ? Translation.tr("The password of the disk has been changed. Other keys that already opened it still do: %1.").arg(others) : Translation.tr("The password of the disk has been changed")
    }
    RecoveryKeyDialog {
        id: recoveryDialog
        explain: root.encryptionError
        replaces: encryption.result?.recovery ?? false
        onCreated: {
            root.encryptionNotice = Translation.tr("The new recovery key is ready");
            encryption.ask(["liminal", "system", "encryption"]);
        }
    }
    SettingDialog {
        id: emptying
        title: Translation.tr("Empty the trash?")
        description: Translation.tr("What it contains will be deleted for good")
        acceptText: Translation.tr("Empty it")
        danger: true
        onAccepted: {
            change.ask(["liminal", "system", "storage", "clean", "trash"]);
            emptying.close();
        }
    }
}
