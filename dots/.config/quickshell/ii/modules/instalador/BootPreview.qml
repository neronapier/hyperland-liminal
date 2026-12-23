pragma ComponentBehavior: Bound
import QtQuick
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/** What the boot menu will look like. It is a screen, so it is dark in the light theme too. */
Rectangle {
    id: root
    property string kind: "limine"
    readonly property color ink: Appearance.m3colors.darkmode ? Appearance.colors.colOnSurface : Appearance.colors.colOnTooltip
    readonly property color accent: Appearance.m3colors.darkmode ? Appearance.colors.colPrimary : Appearance.m3colors.m3primaryFixedDim
    readonly property bool windows: Setup.disks.some(d => d.parts.some(p => p.os.startsWith("Windows")))
    readonly property var entries: ["Liminal OS", ...(windows ? ["Windows"] : [])]

    radius: Appearance.rounding.normal
    color: Appearance.m3colors.m3scrim
    border.width: 1
    border.color: Appearance.colors.colOutlineVariant
    clip: true

    component Mono: StyledText {
        color: root.ink
        shouldUseNumberFont: false
        font.family: Appearance.font.family.monospace
        font.pixelSize: 14
    }
    component Entry: Rectangle {
        id: entry
        property string text: ""
        property bool on: false
        property real pad: 10
        implicitWidth: label.implicitWidth + 2 * pad
        implicitHeight: 26
        color: on ? root.ink : "transparent"
        Mono {
            id: label
            x: entry.pad
            anchors.verticalCenter: parent.verticalCenter
            text: entry.text
            color: entry.on ? root.color : root.ink
        }
    }

    Item { // Limine
        anchors.fill: parent
        visible: root.kind === "limine"
        Mono {
            anchors { horizontalCenter: parent.horizontalCenter; top: parent.top; topMargin: 32 }
            text: "Limine"
            color: root.accent
        }
        Row {
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 32; topMargin: 68 }
            spacing: 24
            Repeater {
                model: [["ARROWS", "Select"], ["ENTER", "Boot"], ["E", "Edit"]]
                Row {
                    id: help
                    required property var modelData
                    spacing: 8
                    Mono { text: help.modelData[0]; color: root.accent }
                    Mono { text: help.modelData[1] }
                }
            }
        }
        Column {
            anchors.centerIn: parent
            anchors.verticalCenterOffset: 12
            Repeater {
                model: root.entries
                Entry {
                    required property string modelData
                    required property int index
                    text: modelData
                    on: index === 0
                }
            }
        }
    }
    Column { // systemd-boot
        anchors.centerIn: parent
        visible: root.kind === "systemd-boot"
        Repeater {
            model: [...root.entries, "Reboot Into Firmware Interface"]
            Entry {
                required property string modelData
                required property int index
                width: 340
                text: modelData
                on: index === 0
            }
        }
    }
    Item { // GRUB
        anchors.fill: parent
        anchors.margins: 32
        visible: root.kind === "grub"
        Mono {
            anchors.horizontalCenter: parent.horizontalCenter
            text: "GNU GRUB"
        }
        Rectangle {
            anchors { fill: parent; topMargin: 34; bottomMargin: 34 }
            color: "transparent"
            border.width: 1
            border.color: root.ink
            Column {
                anchors { left: parent.left; right: parent.right; top: parent.top; margins: 8 }
                Repeater {
                    model: ["Liminal OS", "Advanced options for Liminal OS", ...root.entries.slice(1).map(() => "Windows Boot Manager"), "UEFI Firmware Settings"]
                    Entry {
                        required property string modelData
                        required property int index
                        width: parent.width
                        text: (index === 0 ? "*" : " ") + modelData
                        on: index === 0
                    }
                }
            }
        }
        Mono {
            anchors { bottom: parent.bottom; horizontalCenter: parent.horizontalCenter }
            text: "Use the ↑ and ↓ keys to select which entry is highlighted."
            font.pixelSize: 12
        }
    }
}
