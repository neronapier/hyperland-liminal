pragma ComponentBehavior: Bound
import QtQuick
import Quickshell.Io
import Quickshell.Widgets
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * What the boot menu will look like, with the background and the colours of the theme that will be installed
 * (packages/liminal-os). It is a screen, so it is dark in the light theme too.
 */
Rectangle {
    id: root
    LayoutMirroring.enabled: false // The real one is always written from the left
    LayoutMirroring.childrenInherit: true
    property string kind: "limine"
    readonly property color ink: Appearance.m3colors.darkmode ? Appearance.colors.colOnSurface : Appearance.colors.colOnTooltip
    readonly property bool windows: Setup.disks.some(d => d.parts.some(p => p.os.startsWith("Windows")))
    readonly property var entries: ["Liminal OS", ...(windows ? ["Windows"] : [])]
    /** The real menu is a whole screen: 1080 lines. */
    readonly property real unit: height / 1080

    /** `key` of a theme file: `term_foreground: ffb98a` or `item_color = "#cfc9da"`. */
    function themeColor(file, key, fallback) {
        const found = file.text().match(new RegExp(`^\\s*${key}\\s*[:=]\\s*"?#?([0-9a-fA-F]{6})"?\\s*$`, "m"));
        return found ? `#${found[1]}` : fallback;
    }

    radius: Appearance.rounding.normal
    color: Appearance.m3colors.m3scrim
    border.width: 1
    border.color: Appearance.colors.colOutlineVariant

    component Theme: FileView {
        blockLoading: true
        printErrors: false
    }
    Theme {
        id: limineTheme
        path: "/usr/share/liminal-os/limine/limine.conf"
    }
    Theme {
        id: grubTheme
        path: "/usr/share/grub/themes/liminal/theme.txt"
    }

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
        property bool centered: false
        property color ink: root.ink
        property color paper: root.color
        implicitWidth: label.implicitWidth + 20
        implicitHeight: 26
        color: on ? ink : "transparent"
        Mono {
            id: label
            x: entry.centered ? (entry.width - width) / 2 : 10
            anchors.verticalCenter: parent.verticalCenter
            text: entry.text
            color: entry.on ? entry.paper : entry.ink
        }
    }
    component Backdrop: ClippingRectangle {
        property alias source: picture.source
        anchors.fill: parent
        anchors.margins: 1
        radius: root.radius - 1
        color: "transparent"
        Image {
            id: picture
            anchors.fill: parent
            fillMode: Image.PreserveAspectCrop
            sourceSize.width: 1280
            asynchronous: true
        }
    }

    Item { // Limine
        id: limine
        readonly property color ink: root.themeColor(limineTheme, "term_foreground", root.ink)
        anchors.fill: parent
        visible: root.kind === "limine"
        Backdrop {
            source: limineTheme.loaded ? "file:///usr/share/liminal-os/limine/fondo.png" : ""
        }
        Column {
            anchors.centerIn: parent
            Repeater {
                model: root.entries
                Entry {
                    required property string modelData
                    required property int index
                    text: modelData
                    ink: limine.ink
                    paper: root.themeColor(limineTheme, "backdrop", root.color)
                    on: index === 0
                }
            }
        }
    }
    Column { // systemd-boot
        anchors.centerIn: parent
        visible: root.kind === "systemd-boot"
        Repeater {
            model: root.entries
            Entry {
                required property string modelData
                required property int index
                anchors.horizontalCenter: parent.horizontalCenter
                width: 120
                text: modelData
                centered: true
                on: index === 0
            }
        }
        Item {
            width: 170
            height: 14
            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                width: parent.width
                height: 1
                color: root.ink
            }
        }
        Mono {
            anchors.horizontalCenter: parent.horizontalCenter
            text: `Boot in ${root.windows ? 5 : 2}s.`
        }
    }
    Item { // GRUB
        id: grub
        anchors.fill: parent
        visible: root.kind === "grub"
        Backdrop {
            source: grubTheme.loaded ? "file:///usr/share/grub/themes/liminal/fondo.png" : ""
        }
        Column {
            y: parent.height / 2
            anchors.horizontalCenter: parent.horizontalCenter
            spacing: 8 * root.unit
            Repeater {
                model: ["Liminal OS", Setup.lang === "es" ? "Opciones avanzadas para Liminal OS" : "Advanced options for Liminal OS", ...root.entries.slice(1), Setup.lang === "es" ? "Configuración del equipo (UEFI)" : "UEFI Firmware Settings"]
                Rectangle {
                    id: line
                    required property string modelData
                    required property int index
                    width: 560 * root.unit
                    height: 52 * root.unit
                    radius: height / 2
                    color: index === 0 ? root.themeColor(limineTheme, "term_foreground", root.ink) : "transparent"
                    StyledText {
                        x: 26 * root.unit
                        anchors.verticalCenter: parent.verticalCenter
                        text: line.modelData
                        font.pixelSize: Math.max(10, 24 * root.unit)
                        color: line.index === 0 ? root.themeColor(grubTheme, "selected_item_color", root.color) : root.themeColor(grubTheme, "item_color", root.ink)
                    }
                }
            }
        }
        StyledText { // The countdown
            y: 0.9 * parent.height
            anchors.horizontalCenter: parent.horizontalCenter
            text: root.windows ? "5" : "2"
            font.pixelSize: Math.max(10, 24 * root.unit)
            color: root.themeColor(grubTheme, "color", root.ink)
        }
    }
}
