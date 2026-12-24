import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** One result of the check of the computer: what it is, how it is in one word, and where it is solved. */
SettingRow {
    id: root
    /** `{id, state, title, text, page}`, already in the language of the user. */
    required property var result
    readonly property var icons: ({
        graphics: "developer_board", screen: "monitor", screens: "monitor", kernel: "receipt_long", firmware: "memory", services: "settings",
        wired: "lan", wifi: "wifi", bluetooth: "bluetooth", sound: "volume_up", microphone: "mic", camera: "photo_camera", battery: "battery_full",
        sensors: "device_thermostat", secure: "shield", health: "hard_drive", disk: "speed", suspend: "bedtime", hibernate: "mode_standby"
    })
    readonly property var names: ({
        good: Translation.tr("Works"), warn: Translation.tr("Look at it"), bad: Translation.tr("Fails"), none: Translation.tr("Not checked")
    })
    readonly property color stateColor: root.result.state === "bad" ? Appearance.colors.colError
        : root.result.state === "good" ? Appearance.colors.colPrimary
        : root.result.state === "warn" ? Appearance.colors.colOnLayer2 : Appearance.colors.colOnSurfaceVariant

    icon: root.icons[root.result.id.split("-")[0]] ?? "computer"
    title: root.result.title
    subtitle: root.result.text
    Accessible.description: [root.names[root.result.state], root.subtitle].join(". ")

    SettingButton {
        visible: root.result.page.length > 0 && root.result.state !== "good"
        buttonText: Translation.tr("Open")
        Accessible.name: `${buttonText}: ${root.title}`
        onClicked: Quickshell.execDetached(["liminal", "settings", root.result.page])
    }
    MaterialSymbol {
        Layout.leftMargin: 6
        text: ({ good: "check_circle", warn: "warning", bad: "error", none: "remove" })[root.result.state]
        iconSize: 20
        fill: 1
        color: root.stateColor
    }
    StyledText {
        Layout.rightMargin: 4
        text: root.names[root.result.state]
        font.weight: Font.Medium
        color: root.stateColor
    }
}
