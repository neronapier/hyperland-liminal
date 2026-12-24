pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.functions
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
        return StringUtils.size(bytes);
    }
    readonly property var health: health.result ?? []
    readonly property var healthNames: ({ good: Translation.tr("Good"), worn: Translation.tr("Worn"), failing: Translation.tr("Failing") })
    readonly property var healthIcons: ({ good: "check_circle", worn: "info", failing: "error" })
    /** What it says of itself, in one line. */
    function healthDetails(disk: var): string {
        const parts = [disk.system ? Translation.tr("System disk") : disk.removable ? Translation.tr("External disk") : "", root.size(disk.size)];
        if (disk.temperature !== null) parts.push(`${disk.temperature} °C`);
        if (disk.hours !== null) parts.push(Translation.tr("%1 hours of use").arg(disk.hours.toLocaleString(Qt.locale(), "f", 0)));
        if (disk.used !== null) parts.push(Translation.tr("%1% worn").arg(disk.used));
        return parts.filter(p => p.length > 0).join(" · ");
    }
    /** Why it is not well and what to do; empty if there is nothing to say. */
    function healthAdvice(disk: var): string {
        const why = {
            readonly: Translation.tr("It no longer lets anything be written."),
            spare: Translation.tr("It has almost no spare cells left to replace the damaged ones."),
            power: Translation.tr("It no longer protects what it is writing if the power goes out."),
            sectors: disk.state === "failing" ? Translation.tr("It has %1 damaged sectors.").arg(disk.errors) : Translation.tr("Damaged sectors: %1. It goes on working, but it is best to keep a copy of your files.").arg(disk.errors),
            errors: Translation.tr("Reading errors: %1. It goes on working, but it is best to keep a copy of your files.").arg(disk.errors),
            used: Translation.tr("It has reached the end of the life its manufacturer expected. It may go on for a long time, but it is best to keep a copy of your files."),
            self: Translation.tr("The disk itself warns that it is failing.")
        }[disk.why] ?? "";
        if (disk.state === "failing") return `${why} ${Translation.tr("Copy your files to another disk as soon as you can and replace it.")}`;
        if (disk.hot) return [why, Translation.tr("It is too hot. Check that the air can flow and that the fans turn.")].join(" ").trim();
        return why;
    }
    function refresh() {
        status.ask(["liminal", "system", "storage"]);
        usage.ask(["liminal", "system", "storage", "usage"]);
    }
    Component.onCompleted: {
        refresh();
        encryption.ask(["liminal", "system", "encryption"]);
        health.ask(["liminal", "system", "storage", "health"]);
    }
    property string encryptionNotice
    function encryptionError(error: string): string {
        if (error.toLowerCase().includes("wrong-key")) return Translation.tr("That password does not open the disk. The recovery key also works.");
        if (error.toLowerCase().includes("busy")) return Translation.tr("Another change is being made. Wait a moment.");
        return error;
    }
    SystemCommand { id: encryption }
    SystemCommand { id: status }
    SystemCommand { id: health }
    // The temperature changes while it is being looked at
    Timer {
        interval: 30000
        repeat: true
        running: root.health.length > 0
        onTriggered: if (!health.busy) health.ask(["liminal", "system", "storage", "health"])
    }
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
        section: "health"
        visible: root.health.length > 0
        title: Translation.tr("Disk health")
        Repeater {
            model: ScriptModel { values: root.health; objectProp: "id" }
            SettingRow {
                id: healthRow
                required property var modelData
                readonly property bool failing: modelData.state === "failing"
                readonly property string advice: root.healthAdvice(modelData)
                readonly property color stateColor: failing ? Appearance.colors.colError : modelData.state === "good" ? Appearance.colors.colPrimary : Appearance.colors.colOnLayer2
                icon: "hard_drive"
                title: modelData.name || Translation.tr("Disk")
                subtitle: root.healthDetails(modelData)
                Accessible.description: [root.healthNames[modelData.state], healthRow.subtitle].join(". ")
                MaterialSymbol {
                    text: root.healthIcons[healthRow.modelData.state]
                    iconSize: 20
                    fill: 1
                    color: healthRow.stateColor
                }
                StyledText {
                    Layout.rightMargin: 4
                    text: root.healthNames[healthRow.modelData.state]
                    font.weight: Font.Medium
                    color: healthRow.stateColor
                }
                below: [
                    SettingNotice {
                        error: healthRow.failing
                        icon: healthRow.failing ? "error" : healthRow.modelData.hot ? "device_thermostat" : "info"
                        text: healthRow.advice
                        SettingButton {
                            visible: healthRow.modelData.state !== "good"
                            primary: true
                            buttonText: Translation.tr("Make a backup")
                            onClicked: Quickshell.execDetached(["liminal", "settings", "backup"])
                        }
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
                : since > 0 ? Translation.tr("Created on %1. It opens the disk if you forget the password.").arg(new Date(since * 1000).toLocaleDateString(Translation.locale, Locale.LongFormat))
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
                onClicked: Quickshell.execDetached(["liminal", "files", "open", "--", modelData.path])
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
