pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Bluetooth
import Quickshell.Io
import qs.modules.common
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Bluetooth")
    readonly property BluetoothAdapter adapter: Bluetooth.defaultAdapter
    readonly property var devices: (root.adapter?.devices.values ?? []).filter(d => d)
    readonly property var mine: root.devices.filter(d => d.paired || d.connected).sort((a, b) => (b.connected - a.connected) || a.name.localeCompare(b.name))
    // Without a name there is only an address, which says nothing to anyone.
    readonly property var nearby: root.devices.filter(d => !d.paired && !d.connected && d.deviceName.length > 0).sort((a, b) => a.name.localeCompare(b.name))
    errorSource: change
    SystemCommand { id: change }

    // It only searches while the page is seen.
    function search(on: bool) {
        if (root.adapter?.enabled && root.adapter.discovering !== on) root.adapter.discovering = on;
    }
    // The adapter can arrive after the page, or be another one after plugging it in.
    onAdapterChanged: root.search(true)
    Component.onCompleted: root.search(true)
    Component.onDestruction: root.search(false)
    Connections {
        target: root.adapter
        function onEnabledChanged() {
            root.search(true);
        }
    }

    function icon(device: var): string {
        const i = device.icon ?? "";
        return i.includes("headset") || i.includes("headphones") ? "headphones" : i.includes("audio") ? "speaker" : i.includes("mouse") ? "mouse"
            : i.includes("keyboard") ? "keyboard" : i.includes("gaming") ? "sports_esports" : i.includes("phone") ? "smartphone"
            : i.includes("computer") ? "computer" : i.includes("printer") ? "print" : i.includes("tablet") ? "stylus" : "bluetooth";
    }

    SettingGroup {
        SettingSwitch {
            icon: root.adapter?.enabled ? "bluetooth" : "bluetooth_disabled"
            title: Translation.tr("Bluetooth")
            subtitle: !root.adapter ? Translation.tr("This computer has no Bluetooth, or it is turned off with a switch or a key")
                : root.adapter.enabled ? Translation.tr("The others see it as %1").arg(root.adapter.name) : ""
            enabled: !!root.adapter
            checked: root.adapter?.enabled ?? false
            // With airplane mode it is blocked: this also unblocks it.
            onChanged: on => root.adapter.enabled = on
        }
        SettingSwitch {
            visible: root.adapter?.enabled ?? false
            icon: "visibility"
            title: Translation.tr("Visible to others")
            subtitle: Translation.tr("To pair from a phone or another computer")
            checked: root.adapter?.discoverable ?? false
            onChanged: on => root.adapter.discoverable = on
        }
    }

    SettingGroup {
        visible: root.mine.length > 0
        title: Translation.tr("My devices")
        Repeater {
            model: ScriptModel { values: root.mine }
            SettingRow {
                id: mineRow
                required property var modelData
                readonly property bool working: modelData.state === BluetoothDeviceState.Connecting || modelData.state === BluetoothDeviceState.Disconnecting
                icon: root.icon(modelData)
                title: modelData.name
                subtitle: [modelData.state === BluetoothDeviceState.Connecting ? Translation.tr("Connecting…") : modelData.state === BluetoothDeviceState.Disconnecting ? Translation.tr("Disconnecting…") : modelData.connected ? Translation.tr("Connected") : "",
                    modelData.batteryAvailable ? Translation.tr("Battery: %1 %").arg(Math.round(modelData.battery * 100)) : ""].filter(t => t).join(" · ")
                SettingButton {
                    symbol: "delete"
                    tip: Translation.tr("Forget")
                    onClicked: forgetting.ask(mineRow.modelData)
                }
                SettingButton {
                    enabled: (root.adapter?.enabled ?? false) && !mineRow.working
                    buttonText: mineRow.modelData.connected ? Translation.tr("Disconnect") : Translation.tr("Connect")
                    onClicked: mineRow.modelData.connected ? mineRow.modelData.disconnect() : mineRow.modelData.connect()
                }
            }
        }
    }

    SettingGroup {
        visible: root.adapter?.enabled ?? false
        section: "nearby"
        title: Translation.tr("Nearby")
        description: Translation.tr("Put the device in pairing mode so that it appears")
        actions: MaterialLoadingIndicator {
            visible: root.adapter?.discovering ?? false
            loading: visible
            implicitSize: 28
        }
        StyledText {
            visible: root.nearby.length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("Searching for devices…")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel { values: root.nearby }
            SettingRow {
                id: near
                required property var modelData
                icon: root.icon(modelData)
                title: modelData.name
                SettingButton {
                    enabled: !pairing.running
                    buttonText: Translation.tr("Pair")
                    onClicked: dialog.start(near.modelData)
                }
            }
        }
    }

    Process {
        id: pairing
        stdinEnabled: true
        property string last: ""
        stdout: SplitParser {
            onRead: line => {
                const m = JSON.parse(line);
                if (m.done) dialog.close();
                else if (m.ask) {
                    dialog.asks = m.ask;
                    dialog.code = m.code ?? "";
                    if (m.ask === "code") Qt.callLater(codeField.focusInput);
                } else if (m.show) {
                    dialog.asks = "show";
                    dialog.code = m.show;
                }
            }
        }
        stderr: StdioCollector { id: pairingError }
        onExited: code => {
            dialog.asks = "";
            const text = pairingError.text.trim().replace(/^liminal: /, "");
            if (code !== 0 && dialog.visible) dialog.error = text.charAt(0).toUpperCase() + text.slice(1);
        }
    }

    SettingDialog {
        id: dialog
        property var device: null
        property string asks: ""
        property string code: ""
        function start(device) {
            dialog.device = device;
            dialog.asks = dialog.code = dialog.error = "";
            codeField.text = "";
            dialog.open();
            pairing.exec(["liminal", "system", "bluetooth", "pair", device.dbusPath]);
        }
        title: dialog.device?.name ?? ""
        description: dialog.asks === "confirm" ? Translation.tr("Check that the device shows the same code")
            : dialog.asks === "show" ? Translation.tr("Write this code on the device and press Enter")
            : dialog.asks === "code" ? Translation.tr("Write the code that the device shows. If it does not have one, try 0000 or 1234.")
            : pairing.running ? Translation.tr("Pairing…") : ""
        showAccept: dialog.asks === "confirm" || dialog.asks === "code" || (!pairing.running && dialog.error.length > 0)
        acceptText: dialog.asks === "confirm" ? Translation.tr("It is the same") : dialog.asks === "code" ? Translation.tr("Pair") : Translation.tr("Try again")
        acceptEnabled: dialog.asks !== "code" || codeField.text.trim().length > 0
        onAccepted: {
            if (!pairing.running) {
                dialog.start(dialog.device);
                return;
            }
            pairing.write((dialog.asks === "confirm" ? "yes" : codeField.text.trim()) + "\n");
            dialog.asks = "";
        }
        onClosed: if (pairing.running) {
            dialog.device?.cancelPair();
            pairing.running = false;
        }
        StyledText {
            visible: dialog.code.length > 0 && (dialog.asks === "confirm" || dialog.asks === "show")
            Layout.fillWidth: true
            horizontalAlignment: Text.AlignHCenter
            text: dialog.code
            font.pixelSize: 38
            font.family: Appearance.font.family.numbers
            font.letterSpacing: 4
            color: Appearance.colors.colOnSurface
        }
        SettingField {
            id: codeField
            visible: dialog.asks === "code"
            label: Translation.tr("Code")
            onAccepted: dialog.submit()
        }
        StyledIndeterminateProgressBar {
            Layout.fillWidth: true
            visible: pairing.running && dialog.asks === ""
        }
    }

    SettingDialog {
        id: forgetting
        property var device: null
        function ask(device) {
            forgetting.device = device;
            forgetting.open();
        }
        title: Translation.tr("Forget %1?").arg(forgetting.device?.name ?? "")
        description: Translation.tr("To use it again, it will have to be paired")
        acceptText: Translation.tr("Forget")
        danger: true
        onAccepted: {
            forgetting.device.forget();
            forgetting.close();
        }
    }
}
