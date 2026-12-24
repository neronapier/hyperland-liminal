pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Services.UPower
import qs.modules.common
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Firmware")
    loading: root.info === null && list.error.length === 0
    errorSource: change
    error: list.error
    onErrorClosed: list.error = ""

    /** What `liminal system firmware` says. */
    property var info: null
    /** What `liminal system firmware watch` says: the one in progress, or how the last one ended. */
    property var job: null
    readonly property bool running: root.job?.state === "running"
    /** Also between the click and the first news. */
    readonly property bool working: root.running || order.busy
    readonly property var devices: root.info?.devices ?? []
    readonly property var pending: root.devices.filter(d => d.state !== "current")
    readonly property var current: root.devices.filter(d => d.state === "current")
    readonly property var others: root.info?.others ?? []
    property bool showOthers: false
    /** The one asked about in the dialog. */
    property var chosen: null

    readonly property var icons: ({
        "board": "developer_board", "secure-boot": "verified_user", "disk": "hard_drive", "dock": "dock", "camera": "photo_camera",
        "keyboard": "keyboard", "mouse": "mouse", "display": "monitor", "audio": "headphones", "network": "lan", "usb": "usb",
        "bluetooth": "bluetooth", "battery": "battery_full", "chip": "memory"
    })
    // Why it cannot be done now, or why it did not work.
    readonly property var reasons: ({
        "power": Translation.tr("Plug the computer in to be able to update it."),
        "battery": Translation.tr("The battery is too low. Let it charge for a while."),
        "device-battery": Translation.tr("The battery of the device is too low. Charge it first."),
        "lid": Translation.tr("Open the lid of the computer to be able to update it."),
        "in-use": Translation.tr("Something is using it. Close the programs that use it."),
        "display": Translation.tr("It needs a screen connected to it."),
        "unreachable": Translation.tr("It is not within reach. Turn it on or bring it closer."),
        "license": Translation.tr("Its manufacturer asks for a license to update it."),
        "locked": Translation.tr("It is locked by its manufacturer."),
        "inhibited": Translation.tr("The system does not allow it at the moment."),
        "running": Translation.tr("Another firmware update is in progress. Wait for it to end."),
        "busy": Translation.tr("The device is busy. Wait a moment and try again."),
        "programs": Translation.tr("Programs are being installed or removed. Wait for it to end and try again."),
        "offline": Translation.tr("It could not be downloaded. Check the connection and try again."),
        "denied": Translation.tr("Permission is needed."),
        "signature": Translation.tr("The signature of the file is not valid, so it has not been used."),
        "file": Translation.tr("The file is damaged, so it has not been used. Try again later."),
        "gone": Translation.tr("The device is no longer connected."),
        "changed": Translation.tr("That version is no longer offered. Check again."),
        "action": Translation.tr("The device was waiting for something that was not done in time."),
        "pending": Translation.tr("There is already an update waiting for the restart."),
        "write": Translation.tr("The device stopped answering while it was being written. Do not turn it off: try again."),
        "unsupported": Translation.tr("This device does not admit that version."),
        "system": Translation.tr("This computer does not allow updating it from here."),
        "awake": Translation.tr("The computer could not be kept awake, and without that it is not safe."),
        "silent": Translation.tr("The firmware service does not answer. Restart the computer and try again."),
        "interrupted": Translation.tr("It was cut halfway. Check that the device works, and try again."),
        "other": Translation.tr("The device did not accept the update.")
    })

    function nameOf(device: var): string {
        return device?.kind === "board" ? Translation.tr("Board (BIOS/UEFI)")
            : device?.kind === "secure-boot" ? Translation.tr("Secure Boot: %1").arg(device.name) : device?.name ?? "";
    }
    function size(bytes: real): string {
        return bytes >= 1e6 ? `${(bytes / 1e6).toLocaleString(Qt.locale(), "f", 1)} MB` : `${Math.max(1, Math.round(bytes / 1e3))} KB`;
    }
    function length(seconds: int): string {
        return seconds <= 0 ? "" : seconds <= 90 ? Translation.tr("about a minute") : Translation.tr("about %1 minutes").arg(Math.round(seconds / 60));
    }
    function look(options: var) {
        list.ask(["liminal", "system", "firmware", ...options]);
    }
    function forgetJob() {
        root.job = null;
        change.ask(["liminal", "system", "firmware", "dismiss"], "", () => root.look([]));
    }
    function choose(device: var) {
        root.chosen = device;
        confirming.open();
    }

    // First what is known, and then what LVFS has new.
    Component.onCompleted: {
        root.look([]);
        root.look(["--refresh"]);
    }
    SystemCommand {
        id: list
        onDone: v => root.info = v
    }
    SystemCommand { id: change }
    // What goes wrong before beginning is said here; the rest is in the job.
    SystemCommand {
        id: order
        onFailed: root.look([])
    }
    Process {
        running: true
        command: ["liminal", "system", "firmware", "watch"]
        stdout: SplitParser {
            onRead: line => {
                const before = root.running;
                try {
                    root.job = JSON.parse(line);
                } catch (e) {
                    return;
                }
                if (before !== root.running) root.look([]);
            }
        }
    }
    Connections {
        target: UPower
        function onOnBatteryChanged() {
            if (!root.working) root.look([]);
        }
    }
    // Another program is updating, or fwupd is being installed: neither says when it ends.
    Timer {
        interval: 5000
        repeat: true
        running: ((root.info?.busy ?? false) || root.info?.installed === false) && !root.working && !list.busy
        onTriggered: root.look([])
    }

    // How it went
    SettingNotice {
        id: failure
        readonly property bool shown: root.job?.state === "failed" && !root.working
        readonly property string detail: root.job?.detail ?? ""
        error: true
        text: !shown ? "" : `${Translation.tr("%1 could not be updated.").arg(root.nameOf(root.job))} ${root.reasons[root.job.error] ?? root.reasons.other}`
        SettingButton {
            visible: ["other", "write", "system", "unsupported", "file", "awake"].includes(root.job?.error) && failure.detail.length > 0
            buttonText: Translation.tr("Details")
            onClicked: details.show(failure.detail)
        }
        SettingButton {
            symbol: "close"
            tip: Translation.tr("Close")
            onClicked: root.forgetJob()
        }
    }
    SettingNotice {
        icon: "check_circle"
        text: root.job?.state !== "done" || root.job.restart || root.job.shutdown || root.job.activate || root.working ? ""
            : [Translation.tr("%1 now has version %2.").arg(root.nameOf(root.job)).arg(root.job.version), root.job.message ?? ""].join(" ").trim()
        SettingButton {
            symbol: "close"
            tip: Translation.tr("Close")
            onClicked: root.forgetJob()
        }
    }
    // The one that ended while the computer was starting
    SettingNotice {
        readonly property var result: root.info?.result ?? null
        error: result !== null && !result.ok
        icon: error ? "error" : "check_circle"
        text: !result || root.working ? "" : result.ok ? Translation.tr("%1 now has version %2.").arg(root.nameOf(result)).arg(result.version)
            : Translation.tr("%1 could not be updated when restarting. It keeps the version it had and goes on working.").arg(root.nameOf(result))
        SettingButton {
            visible: parent.parent.parent.error && (root.info?.result?.detail ?? "").length > 0
            buttonText: Translation.tr("Details")
            onClicked: details.show(root.info.result.detail)
        }
        SettingButton {
            symbol: "close"
            tip: Translation.tr("Close")
            onClicked: root.forgetJob()
        }
    }
    SettingNotice {
        readonly property bool off: root.devices.some(d => d.state === "shutdown")
        icon: off ? "power_settings_new" : "restart_alt"
        text: root.working ? "" : off ? Translation.tr("Turn off the computer completely to finish. Until then everything goes on as before.")
            : root.devices.some(d => d.state === "restart") ? Translation.tr("Restart the computer to finish. Until then everything goes on as before.") : ""
        SettingButton {
            primary: true
            buttonText: parent.parent.parent.off ? Translation.tr("Turn off…") : Translation.tr("Restart…")
            onClicked: restarting.open()
        }
    }
    SettingNotice {
        icon: "hourglass_top"
        text: (root.info?.busy ?? false) && !root.working ? Translation.tr("Another program is updating firmware. Do not turn off the computer.") : ""
    }
    SettingNotice {
        icon: "wifi_off"
        text: (root.info?.offline ?? false) && root.job?.error !== "offline" ? Translation.tr("LVFS, where the manufacturers publish their firmware, cannot be reached. This is what was known the last time.") : ""
    }

    // Without the service there is nothing to show
    SettingGroup {
        visible: root.info?.installed === false
        SettingRow {
            icon: "memory"
            title: Translation.tr("fwupd is needed to update the firmware")
            subtitle: Translation.tr("It is free, and it is the one that knows how to talk to each device")
            SettingButton {
                primary: true
                buttonText: Translation.tr("Install")
                onClicked: Quickshell.execDetached(["liminal", "apps", "open", "package/fwupd"])
            }
        }
    }

    SettingGroup {
        section: "devices"
        visible: root.info?.installed ?? false
        title: root.pending.length > 0 ? Translation.tr("Updates") : Translation.tr("Devices")
        description: [Translation.tr("Firmware is the program that each device carries inside."),
            root.info?.checked ? Translation.tr("Last list of LVFS: %1.").arg(new Date(root.info.checked * 1000).toLocaleDateString(Translation.locale, Locale.ShortFormat)) : ""].join(" ").trim()
        actions: SettingButton {
            symbol: "refresh"
            tip: list.busy ? Translation.tr("Checking…") : Translation.tr("Check again")
            enabled: !list.busy && !root.working
            onClicked: root.look(["--refresh", "--force"])
        }
        SettingRow {
            visible: root.pending.length === 0
            icon: list.busy ? "sync" : root.devices.length > 0 ? "check_circle" : "memory"
            title: list.busy ? Translation.tr("Checking…") : root.devices.length > 0 ? Translation.tr("Everything is up to date")
                : Translation.tr("No device in this computer is updated from here")
            subtitle: list.busy || root.devices.length > 0 ? "" : Translation.tr("Their manufacturers do not publish the firmware in LVFS. Look for it in their web pages.")
        }
        Repeater {
            model: ScriptModel { values: root.pending; objectProp: "id" }
            ColumnLayout {
                id: row
                required property var modelData
                readonly property var release: row.modelData.release
                readonly property bool active: root.running && root.job.device === row.modelData.id
                Layout.fillWidth: true
                spacing: 0
                SettingRow {
                    id: line
                    icon: root.icons[row.modelData.kind] ?? "memory"
                    title: root.nameOf(row.modelData)
                    subtitle: {
                        const d = row.modelData;
                        const waiting = { "restart": Translation.tr("Ready: it will be installed when restarting"), "shutdown": Translation.tr("Ready: it will finish when turning off"),
                            "activate": Translation.tr("Installed: it has yet to be put into use") }[d.state];
                        if (waiting) return waiting;
                        return [d.vendor, `${d.version ?? "?"} → ${row.release.version}`, d.restarts ? Translation.tr("needs a restart") : d.shutdown ? Translation.tr("needs turning off") : ""]
                            .filter(t => t).join(" · ") + (d.problem ? "\n" + (root.reasons[d.problem] ?? root.reasons.inhibited) : "");
                    }
                    SettingButton {
                        visible: row.modelData.state === "update" && !row.active
                        enabled: !root.working && !row.modelData.problem && !(root.info?.busy ?? false)
                        primary: true
                        buttonText: Translation.tr("Update…")
                        Accessible.name: `${buttonText} ${line.title}`
                        onClicked: root.choose(row.modelData)
                    }
                    SettingButton {
                        visible: row.modelData.state === "activate"
                        enabled: !change.busy && !root.working
                        primary: true
                        buttonText: Translation.tr("Put into use")
                        tip: Translation.tr("The device restarts, and stops working for a moment")
                        onClicked: change.ask(["liminal", "system", "firmware", "activate", row.modelData.id], "", () => root.look([]))
                    }
                }
                ColumnLayout {
                    visible: row.modelData.state === "update" && !row.active
                    Layout.fillWidth: true
                    Layout.leftMargin: 54
                    Layout.rightMargin: 16
                    Layout.bottomMargin: 14
                    spacing: 6
                    RowLayout {
                        visible: (row.release?.urgency ?? 0) >= 3
                        spacing: 6
                        MaterialSymbol {
                            text: "priority_high"
                            iconSize: 18
                            color: Appearance.colors.colPrimary
                        }
                        StyledText {
                            text: row.release?.urgency === 4 ? Translation.tr("Its manufacturer considers it critical") : Translation.tr("Its manufacturer considers it important")
                            font.pixelSize: Appearance.font.pixelSize.smallie
                            font.weight: Font.Medium
                            color: Appearance.colors.colPrimary
                        }
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: row.release?.notes[0]?.[0] ?? Translation.tr("Its manufacturer does not say what changes.")
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        font.pixelSize: Appearance.font.pixelSize.smallie
                        color: Appearance.colors.colOnLayer2
                    }
                }
                Progress { visible: row.active }
            }
        }
    }

    SettingGroup {
        visible: root.pending.length > 0 && root.current.length > 0
        title: Translation.tr("Up to date")
        Devices { model: root.current }
    }
    SettingGroup {
        visible: root.pending.length === 0 && root.current.length > 0
        Devices { model: root.current }
    }

    // Those that are not updated from here, only for whoever looks for them
    ColumnLayout {
        visible: root.others.length > 0
        Layout.fillWidth: true
        spacing: 8
        SettingButton {
            symbol: root.showOthers ? "expand_less" : "expand_more"
            buttonText: root.showOthers ? Translation.tr("Hide those that are not updated from here")
                : root.others.length === 1 ? Translation.tr("And 1 that is not updated from here") : Translation.tr("And %1 that are not updated from here").arg(root.others.length)
            colBackground: "transparent"
            colBackgroundHover: Appearance.colors.colLayer1Hover
            colText: Appearance.colors.colOnSurfaceVariant
            onClicked: root.showOthers = !root.showOthers
        }
        SettingGroup {
            visible: root.showOthers
            Devices { model: root.others }
        }
    }

    SecureBootGroup { bitlocker: root.info?.bitlocker ?? false }

    SettingGroup {
        section: "privacy"
        visible: root.info?.installed ?? false
        title: Translation.tr("Privacy")
        SettingSwitch {
            icon: "outgoing_mail"
            title: Translation.tr("Send how the updates went")
            subtitle: Translation.tr("LVFS receives the model of the device, its versions, the system in use and an anonymous number of this computer. It helps to withdraw the versions that fail.")
            checked: root.info?.reports ?? false
            busy: change.busy
            enabled: !root.working && !(root.info?.busy ?? false)
            onChanged: on => change.ask(["liminal", "system", "firmware", "reports", on ? "on" : "off"], "", () => root.look([]))
        }
    }

    component Devices: Repeater {
        SettingRow {
            required property var modelData
            icon: root.icons[modelData.kind] ?? "memory"
            title: root.nameOf(modelData)
            subtitle: [modelData.vendor, modelData.version ? Translation.tr("version %1").arg(modelData.version) : ""].filter(t => t).join(" · ")
        }
    }

    /** How far it is, and what the user has to do meanwhile. */
    component Progress: ColumnLayout {
        id: bar
        readonly property var request: root.job?.request ?? null
        readonly property string asked: !bar.request ? "" : ({
            "do-not-power-off": Translation.tr("Do not turn it off or unplug it."),
            "remove-replug": Translation.tr("Now unplug the device and plug it in again."),
            "insert-usb-cable": Translation.tr("Now connect the USB cable of the device."),
            "remove-usb-cable": Translation.tr("Now disconnect the USB cable of the device."),
            "press-unlock": Translation.tr("Now press the unlock button of the device.")
        })[bar.request.id] ?? bar.request.message
        Layout.fillWidth: true
        // Under the text of its row
        Layout.leftMargin: 54
        Layout.rightMargin: 16
        Layout.bottomMargin: 14
        spacing: 8
        StyledProgressBar {
            Layout.fillWidth: true
            Layout.preferredHeight: 6
            valueBarHeight: 6
            value: root.job?.progress ?? 0
            Accessible.role: Accessible.ProgressBar
            Accessible.name: status.text
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: 12
            StyledText {
                id: status
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font.pixelSize: Appearance.font.pixelSize.smallie
                font.features: ({ "tnum": 1 })
                color: Appearance.colors.colOnSurfaceVariant
                text: root.job?.step === "download" && !root.job.total ? Translation.tr("Downloading…") : root.job?.step === "download" ? Translation.tr("Downloading: %1 of %2").arg(root.size(root.job.got ?? 0)).arg(root.size(root.job.total ?? 0))
                    : root.job?.step === "install" ? Translation.tr("Installing: %1 %. Do not turn off the computer or unplug anything.").arg(Math.round((root.job.progress ?? 0) * 100))
                    : Translation.tr("Preparing…")
            }
            SettingButton {
                visible: root.job?.cancellable ?? false
                enabled: !change.busy
                buttonText: Translation.tr("Cancel")
                onClicked: change.ask(["liminal", "system", "firmware", "cancel"])
            }
        }
        RowLayout {
            visible: bar.asked.length > 0
            Layout.fillWidth: true
            spacing: 8
            MaterialSymbol {
                text: "back_hand"
                iconSize: 20
                color: Appearance.colors.colPrimary
            }
            StyledText {
                Layout.fillWidth: true
                text: bar.asked
                textFormat: Text.PlainText
                wrapMode: Text.Wrap
                font.weight: Font.Medium
                color: Appearance.colors.colOnLayer2
                Accessible.role: Accessible.AlertMessage
                Accessible.name: text
            }
        }
    }

    component Fact: RowLayout {
        property alias symbol: symbolItem.text
        property alias text: textItem.text
        property bool strong: false
        Layout.fillWidth: true
        spacing: 10
        MaterialSymbol {
            id: symbolItem
            Layout.alignment: Qt.AlignTop
            iconSize: 20
            color: parent.strong ? Appearance.colors.colError : Appearance.colors.colOnSurfaceVariant
        }
        StyledText {
            id: textItem
            Layout.fillWidth: true
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurface
        }
    }

    SettingDialog {
        id: confirming
        readonly property var device: root.chosen
        readonly property var release: root.chosen?.release ?? null
        dialogWidth: 520
        title: Translation.tr("Update %1?").arg(root.nameOf(device))
        description: [`${device?.version ?? "?"} → ${release?.version ?? ""}`, root.length(release?.seconds ?? 0)].filter(t => t).join(" · ")
        acceptText: Translation.tr("Update")
        onAccepted: {
            root.job = null;
            order.ask(["liminal", "system", "firmware", "install", device.id, release.version]);
            confirming.close();
        }

        Fact {
            symbol: "warning"
            strong: true
            text: confirming.device?.internal ? Translation.tr("If it is cut halfway, the computer may not start again. Do not turn it off until it ends.")
                : Translation.tr("If it is cut halfway, the device may stop working. Do not disconnect it or turn off the computer until it ends.")
        }
        Fact {
            visible: Battery.available
            symbol: "power"
            strong: UPower.onBattery
            text: UPower.onBattery ? Translation.tr("The computer is running on battery: plug it in before continuing.") : Translation.tr("Keep the computer plugged in from beginning to end.")
        }
        Fact {
            visible: confirming.device?.restarts || confirming.device?.shutdown || false
            symbol: "restart_alt"
            text: confirming.device?.shutdown ? Translation.tr("It ends when the computer is turned off and on again.")
                : Translation.tr("It ends on restarting, whenever you choose. The screen may stay black for several minutes: wait.")
        }
        Fact {
            visible: confirming.device?.usable === false && !confirming.device?.restarts
            symbol: "do_not_disturb_on"
            text: Translation.tr("It will not be possible to use it meanwhile.")
        }
        Fact {
            visible: (root.info?.bitlocker ?? false) && (confirming.device?.unlocks ?? false)
            symbol: "key"
            strong: true
            text: Translation.tr("This computer has a disk encrypted by Windows (BitLocker). Afterwards, Windows may ask for its recovery key: have it at hand before continuing. It is in your Microsoft account, in aka.ms/myrecoverykey.")
        }
        Fact {
            visible: confirming.release?.community ?? false
            symbol: "groups"
            text: Translation.tr("This version is not made by the manufacturer, but by the community.")
        }
        StyledText {
            Layout.topMargin: 6
            text: Translation.tr("What changes")
            font.weight: Font.DemiBold
            color: Appearance.colors.colOnSurface
        }
        Repeater {
            model: confirming.release?.notes ?? []
            RowLayout {
                id: note
                required property var modelData
                Layout.fillWidth: true
                spacing: 8
                StyledText {
                    visible: note.modelData[1]
                    Layout.alignment: Qt.AlignTop
                    text: "•"
                    color: Appearance.colors.colOnSurfaceVariant
                }
                StyledText {
                    Layout.fillWidth: true
                    text: note.modelData[0]
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    color: Appearance.colors.colOnSurfaceVariant
                }
            }
        }
        StyledText {
            visible: (confirming.release?.notes.length ?? 0) === 0
            Layout.fillWidth: true
            text: Translation.tr("Its manufacturer does not say what changes.")
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
        }
    }
    SettingDialog {
        id: details
        property string text
        function show(what: string) {
            details.text = what;
            details.open();
        }
        title: Translation.tr("Details")
        description: details.text
        cancelText: Translation.tr("Close")
        acceptText: Translation.tr("Copy")
        onAccepted: {
            Quickshell.clipboardText = details.text;
            details.close();
        }
    }
    SettingDialog {
        id: restarting
        readonly property bool off: root.devices.some(d => d.state === "shutdown")
        title: off ? Translation.tr("Turn off now?") : Translation.tr("Restart now?")
        description: off ? Translation.tr("Save what you have open first") : Translation.tr("Save what you have open first. The screen may stay black for several minutes while the firmware is installed: do not turn off the computer.")
        acceptText: off ? Translation.tr("Turn off") : Translation.tr("Restart")
        onAccepted: Quickshell.execDetached(["systemctl", off ? "poweroff" : "reboot", "--no-wall"])
    }
}
