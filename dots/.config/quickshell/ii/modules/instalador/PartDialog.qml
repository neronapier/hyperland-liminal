pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/** Creates a partition in a hole, or changes what is done with one. Gives an operation of the contract. */
SetupDialog {
    id: root

    property var parts: []
    property var part: null
    signal saved(var old, var op)

    readonly property bool creating: root.part?.fs === "free" || root.part?.change?.op === "create"
    /** Up to where one that was just created can grow: also over the hole that comes after. */
    readonly property real room: {
        if (!root.part)
            return 0;
        const i = root.parts.findIndex(p => p.start === root.part.start);
        const next = root.parts[i + 1];
        return Math.floor((root.part.size + (root.part.fs !== "free" && next?.fs === "free" ? next.size : 0)) / Setup.mib);
    }
    property bool format: false
    property string fs: "btrfs"
    property string mount: ""
    property bool encrypted: false
    readonly property int megas: parseInt(sizeField.text) || 0
    readonly property bool taken: root.mount !== "" && root.parts.some(p => p.mount === root.mount && p.start !== root.part?.start)
    readonly property string problem: {
        if (root.creating && (root.megas < 8 || root.megas > root.room))
            return Translation.tr("The size goes from 8 to %1 MiB.").arg(root.room.toLocaleString(Setup.numbers, "f", 0));
        if (root.taken)
            return Translation.tr("Another partition already uses that mount point.");
        if (Setup.isBoot(root.mount) && root.finalFs !== "fat32")
            return Translation.tr("The boot partition has to be FAT32.");
        if (["/", "/home"].includes(root.mount) && ["fat32", "ntfs", "exfat", "swap", ""].includes(root.finalFs))
            return Translation.tr("Linux cannot use that file system for «%1».").arg(root.mount);
        if (root.mount === "swap" && root.finalFs !== "swap")
            return Translation.tr("To use it as swap it has to be formatted.");
        if (root.mount === "/" && !root.format && !root.creating)
            return Translation.tr("The system partition has to be formatted.");
        if (root.encrypted && !Setup.encryptReady)
            return Translation.tr("The password needs 8 characters, and has to be the same twice.");
        return "";
    }
    readonly property string finalFs: root.creating || root.format ? root.fs : root.part?.fs === "vfat" ? "fat32" : root.part?.fs ?? ""
    readonly property var mounts: [
        { key: "", name: Translation.tr("None") },
        { key: "/", name: "/", detail: Translation.tr("The system") },
        { key: "/boot", name: "/boot", detail: Translation.tr("Startup, in FAT32") },
        { key: "/home", name: "/home", detail: Translation.tr("Your files") },
        { key: "/var", name: "/var" },
        { key: "/opt", name: "/opt" },
        { key: "/srv", name: "/srv" },
        { key: "swap", name: Translation.tr("Swap") }
    ]

    function ask(part) {
        root.part = part;
        const change = part.change;
        root.format = change?.format ?? false;
        root.fs = change?.fs || "btrfs";
        root.mount = part.mount ?? "";
        root.encrypted = change?.encrypt ?? false;
        labelField.text = part.fs === "free" ? "" : part.label;
        sizeField.text = Math.floor(part.size / Setup.mib);
        root.open();
    }
    /** What almost always goes with each mount point. */
    function chooseMount(mount) {
        root.mount = mount;
        if (Setup.isBoot(mount)) {
            root.fs = "fat32";
            root.encrypted = false;
            if (root.part.fs === "free" && root.megas === Math.floor(root.part.size / Setup.mib))
                sizeField.text = Math.min(1024, root.room);
        } else if (mount === "swap") {
            root.fs = "swap";
            root.encrypted = false;
        } else if (mount !== "" && ["fat32", "swap"].includes(root.fs)) {
            root.fs = "btrfs";
        }
        if (!root.creating && (mount === "/" || (mount === "swap" && root.part.fs !== "swap")))
            root.format = true;
    }

    width: 520
    title: root.part?.fs === "free" ? Translation.tr("Create partition") : root.creating ? Translation.tr("Edit new partition") : Translation.tr("Edit %1").arg(root.part?.path ?? "")
    icon: root.part?.fs === "free" ? "add_circle" : "edit"
    canAccept: root.problem === ""
    onOpened: root.creating ? sizeField.forceActiveFocus() : keepOption.forceActiveFocus()
    onAccepted: {
        const p = root.part;
        const label = labelField.text.trim();
        if (root.creating) {
            root.saved(p.change, { op: "create", start: p.start, size: root.megas * Setup.mib, fs: root.fs, mount: root.mount, label: label, encrypt: root.encrypted });
        } else if (!root.format && root.mount === "") {
            root.saved(p.change, null);
        } else {
            root.saved(p.change, { op: "use", part: p.path, format: root.format, fs: root.finalFs, mount: root.mount, label: root.format ? label : p.label });
        }
    }

    component Name: StyledText {
        Layout.preferredWidth: 130
        horizontalAlignment: Text.AlignRight
        color: Appearance.colors.colOnSurfaceVariant
        wrapMode: Text.Wrap
    }

    GridLayout {
        Layout.fillWidth: true
        columns: 2
        columnSpacing: 14
        rowSpacing: 10

        Name { text: Translation.tr("Size:"); visible: root.creating }
        RowLayout {
            visible: root.creating
            spacing: 10
            Field {
                id: sizeField
                Layout.preferredWidth: 130
                validator: IntValidator { bottom: 0 }
                Keys.onUpPressed: text = Math.min(root.room, root.megas + 1024)
                Keys.onDownPressed: text = Math.max(8, root.megas - 1024)
            }
            StyledText {
                Layout.fillWidth: true
                text: `MiB  ·  ${Setup.size(root.megas * Setup.mib)}`
                color: Appearance.colors.colOnSurfaceVariant
            }
        }

        Name { text: Translation.tr("Contents:"); visible: !root.creating }
        RowLayout {
            visible: !root.creating
            spacing: 4
            StyledRadioButton {
                id: keepOption
                description: Translation.tr("Keep it")
                checked: !root.format
                activeFocusOnTab: true
                onClicked: root.format = false
                FocusRing { target: keepOption; gap: 0 }
            }
            StyledRadioButton {
                id: formatOption
                description: Translation.tr("Format it")
                checked: root.format
                activeFocusOnTab: true
                onClicked: root.format = true
                FocusRing { target: formatOption; gap: 0 }
            }
        }

        Name { text: Translation.tr("Mount point:") }
        Choice {
            Layout.fillWidth: true
            options: root.mounts
            value: root.mount
            onChosen: key => root.chooseMount(key)
        }

        Name { text: Translation.tr("File system:") }
        Choice {
            Layout.fillWidth: true
            enabled: root.creating || root.format
            options: [...(Setup.info?.filesystems ?? []), "fat32", "swap"].map(f => ({ key: f, name: Setup.fsName(f) }))
            value: root.finalFs
            placeholder: Setup.fsName(root.part?.fs ?? "")
            onChosen: key => {
                root.fs = key;
                if (key === "swap")
                    root.mount = "swap";
                else if (root.mount === "swap")
                    root.mount = "";
                if (key === "swap" || key === "fat32")
                    root.encrypted = false;
            }
        }

        Name { text: Translation.tr("Label:") }
        Field {
            id: labelField
            Layout.fillWidth: true
            enabled: root.creating || root.format
            opacity: enabled ? 1 : 0.55
            maximumLength: root.fs === "fat32" ? 11 : 16
            validator: RegularExpressionValidator { regularExpression: /[\w .-]*/ }
        }

        Item { visible: root.creating && root.mount === "/" }
        Check {
            visible: root.creating && root.mount === "/"
            Layout.fillWidth: true
            text: Translation.tr("Encrypt")
            checked: root.encrypted
            onToggled: {
                root.encrypted = checked;
                Setup.encrypt = checked;
            }
        }
        Name { visible: root.encrypted; text: Translation.tr("Password:") }
        RowLayout {
            visible: root.encrypted
            spacing: 8
            Field {
                Layout.fillWidth: true
                Layout.preferredWidth: 1
                secret: true
                Accessible.name: Translation.tr("Disk password")
                text: Setup.encryptPassword
                onTextEdited: Setup.encryptPassword = text
            }
            Field {
                Layout.fillWidth: true
                Layout.preferredWidth: 1
                secret: true
                placeholderText: Translation.tr("Repeat it")
                text: Setup.encryptRepeat
                onTextEdited: Setup.encryptRepeat = text
            }
        }
    }
    Item { // Always there, so that the buttons do not move while typing
        Layout.fillWidth: true
        implicitHeight: Math.max(20, note.implicitHeight)
        Hint {
            id: note
            width: parent.width
            kind: root.problem ? "warn" : "danger"
            text: root.problem || (root.format && !root.creating ? Translation.tr("Everything on that partition will be erased.") : "")
        }
    }
}
