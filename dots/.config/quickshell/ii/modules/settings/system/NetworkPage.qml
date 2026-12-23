pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Dialogs
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Network")
    loading: !status.loaded && status.error.length === 0
    errorSource: change
    error: status.error
    onErrorClosed: change.error = status.error = ""

    readonly property var info: status.result ?? ({ devices: [], connections: [], wifi: {} })
    property var networks: []
    property bool scanned: false
    /** Uuid or name of what is being connected. */
    property string working: ""
    readonly property var vpns: root.info.connections.filter(c => c.kind === "vpn" || c.kind === "wireguard")
    readonly property var cards: root.info.devices.filter(d => d.kind === "ethernet")

    function refresh() {
        if (!status.busy) status.ask(["liminal", "system", "network"]);
        if (root.info.wifi.present && root.info.wifi.on && !wifi.busy) wifi.ask(["liminal", "system", "network", "wifi"]);
    }
    function scan() {
        if (!wifi.busy) wifi.ask(["liminal", "system", "network", "wifi", "--scan"]);
    }
    function run(what: string, args: var) {
        root.working = what;
        change.ask(args);
    }
    function connectionOf(uuid: string): var {
        return root.info.connections.find(c => c.uuid === uuid) ?? null;
    }
    function strengthIcon(s: int): string {
        return s > 80 ? "signal_wifi_4_bar" : s > 60 ? "network_wifi_3_bar" : s > 40 ? "network_wifi_2_bar" : s > 20 ? "network_wifi_1_bar" : "signal_wifi_0_bar";
    }
    function stateText(state: string): string {
        return state === "connected" ? Translation.tr("Connected") : state === "connecting" ? Translation.tr("Connecting…") : state === "disconnecting" ? Translation.tr("Disconnecting…") : "";
    }
    function join(network: var) {
        if (network.uuid) root.run(network.ssid, ["liminal", "system", "network", "up", network.uuid]);
        else if (network.security === "open") root.run(network.ssid, ["liminal", "system", "network", "join", "--security", "open", "--", network.ssid]);
        else password.ask(network);
    }

    SystemCommand {
        id: status
        Component.onCompleted: ask(["liminal", "system", "network"])
        onDone: result => {
            if (result.wifi.present && result.wifi.on && !root.scanned && !wifi.busy) root.scan();
            if (!result.wifi.on) {
                root.networks = [];
                root.scanned = false;
            }
        }
    }
    SystemCommand {
        id: wifi
        onDone: result => {
            root.networks = result;
            root.scanned = true;
        }
        onFailed: root.scanned = true
    }
    SystemCommand {
        id: change
        onDone: {
            root.working = "";
            root.refresh();
        }
        onFailed: {
            root.working = "";
            root.refresh();
        }
    }
    Timer { interval: 2500; running: true; repeat: true; onTriggered: root.refresh() }
    Timer { interval: 20000; running: root.scanned; repeat: true; onTriggered: root.scan() }

    SettingNotice {
        visible: root.info.airplane ?? false
        icon: "flight"
        text: Translation.tr("Airplane mode is on: Wi-Fi and Bluetooth are off")
    }

    SettingGroup {
        section: "wired"
        visible: root.cards.length > 0
        title: Translation.tr("Wired")
        Repeater {
            model: ScriptModel { values: root.cards; objectProp: "name" }
            SettingRow {
                id: card
                required property var modelData
                icon: "lan"
                title: root.connectionOf(modelData.uuid)?.name || modelData.name
                subtitle: !modelData.cable ? Translation.tr("Cable unplugged")
                    : modelData.state === "connected" ? [Translation.tr("Connected"), modelData.ipv4?.[0], modelData.speed > 0 ? (modelData.speed >= 1000 ? `${modelData.speed / 1000} Gb/s` : `${modelData.speed} Mb/s`) : ""].filter(t => t).join(" · ")
                    : root.stateText(modelData.state) || Translation.tr("Disconnected")
                SettingButton {
                    visible: card.modelData.cable && card.modelData.state !== "connected" && !!reserve
                    readonly property var reserve: root.info.connections.find(c => c.kind === "ethernet")
                    buttonText: Translation.tr("Connect")
                    onClicked: root.run(card.modelData.name, ["liminal", "system", "network", "up", reserve.uuid])
                }
                SettingButton {
                    visible: card.modelData.state === "connected" && !!card.modelData.uuid
                    symbol: "tune"
                    tip: Translation.tr("Options")
                    onClicked: options.edit(card.modelData.uuid)
                }
            }
        }
    }

    SettingGroup {
        section: "wifi"
        title: Translation.tr("Wi-Fi")
        actions: [
            SettingButton {
                visible: (root.info.wifi.on && root.info.wifi.present) ?? false
                symbol: "refresh"
                enabled: !wifi.busy
                tip: Translation.tr("Search again")
                onClicked: root.scan()
            }
        ]
        SettingSwitch {
            icon: root.info.wifi.on ? "wifi" : "wifi_off"
            title: Translation.tr("Use Wi-Fi")
            subtitle: !root.info.wifi.present ? Translation.tr("This computer has no Wi-Fi card")
                : root.info.wifi.blocked ? Translation.tr("It is turned off with a switch or a key of the computer") : ""
            enabled: root.info.wifi.present === true && !root.info.wifi.blocked
            checked: (root.info.wifi.on && root.info.wifi.present) ?? false
            busy: change.busy
            onChanged: on => change.ask(["liminal", "system", "network", "radio", "wifi", on ? "on" : "off"])
        }
        StyledText {
            visible: (root.info.wifi.on && root.info.wifi.present && root.networks.length === 0) ?? false
            Layout.fillWidth: true
            Layout.margins: 16
            text: root.scanned && !wifi.busy ? Translation.tr("No networks nearby. Move closer to the router and search again.") : Translation.tr("Searching for networks…")
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel { values: root.networks; objectProp: "ssid" }
            SettingRow {
                id: network
                required property var modelData
                readonly property bool busy: change.busy && root.working === modelData.ssid
                icon: root.strengthIcon(modelData.strength)
                title: modelData.ssid
                subtitle: busy ? Translation.tr("Connecting…") : [root.stateText(modelData.state) || (modelData.uuid ? Translation.tr("Saved") : ""), modelData.security === "open" ? Translation.tr("Open network") : "", modelData.band].filter(t => t).join(" · ")
                MaterialSymbol {
                    visible: network.modelData.security !== "open" && !network.modelData.uuid
                    text: "lock"
                    iconSize: 18
                    color: Appearance.colors.colOnSurfaceVariant
                }
                SettingButton {
                    visible: !!network.modelData.uuid
                    symbol: "tune"
                    tip: Translation.tr("Options")
                    onClicked: options.edit(network.modelData.uuid)
                }
                SettingButton {
                    readonly property bool on: network.modelData.state === "connected"
                    enabled: !change.busy
                    buttonText: on ? Translation.tr("Disconnect") : Translation.tr("Connect")
                    onClicked: on ? root.run(network.modelData.ssid, ["liminal", "system", "network", "down", network.modelData.uuid]) : root.join(network.modelData)
                }
            }
        }
        SettingRow {
            visible: (root.info.wifi.on && root.info.wifi.present) ?? false
            icon: "wifi_find"
            title: Translation.tr("Hidden network")
            subtitle: Translation.tr("Connect to a network that does not announce its name")
            clickable: true
            onClicked: password.ask(null)
        }
    }

    SettingGroup {
        id: savedGroup
        readonly property var saved: root.info.connections.filter(c => c.kind === "wifi" && !root.networks.some(n => n.uuid === c.uuid))
        visible: savedGroup.saved.length > 0
        title: Translation.tr("Saved networks out of reach")
        Repeater {
            model: ScriptModel { values: savedGroup.saved; objectProp: "uuid" }
            SettingRow {
                id: savedRow
                required property var modelData
                icon: "bookmark"
                title: modelData.ssid || modelData.name
                SettingButton {
                    symbol: "tune"
                    tip: Translation.tr("Options")
                    onClicked: options.edit(savedRow.modelData.uuid)
                }
            }
        }
    }

    SettingGroup {
        section: "vpn"
        title: Translation.tr("VPN")
        description: Translation.tr("WireGuard (.conf) and OpenVPN (.ovpn) files, as given by the company or the provider")
        actions: SettingButton {
            symbol: "add"
            buttonText: Translation.tr("Import file")
            onClicked: vpnFile.open()
        }
        StyledText {
            visible: root.vpns.length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("There is no VPN set up")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel { values: root.vpns; objectProp: "uuid" }
            SettingRow {
                id: vpn
                required property var modelData
                readonly property bool on: modelData.state === "connected" || modelData.state === "connecting"
                icon: "vpn_key"
                title: modelData.name
                subtitle: [modelData.kind === "wireguard" ? "WireGuard" : "OpenVPN", change.busy && root.working === modelData.uuid ? Translation.tr("Connecting…") : root.stateText(modelData.state)].filter(t => t).join(" · ")
                SettingButton {
                    symbol: "tune"
                    tip: Translation.tr("Options")
                    onClicked: options.edit(vpn.modelData.uuid)
                }
                SettingButton {
                    enabled: !change.busy
                    buttonText: vpn.on ? Translation.tr("Disconnect") : Translation.tr("Connect")
                    onClicked: root.run(vpn.modelData.uuid, ["liminal", "system", "network", vpn.on ? "down" : "up", vpn.modelData.uuid])
                }
            }
        }
    }

    SettingGroup {
        section: "airplane"
        SettingSwitch {
            icon: "flight"
            title: Translation.tr("Airplane mode")
            subtitle: Translation.tr("Turns off Wi-Fi and Bluetooth at once")
            checked: root.info.airplane ?? false
            busy: change.busy
            onChanged: on => change.ask(["liminal", "system", "network", "radio", "airplane", on ? "on" : "off"])
        }
    }

    FileDialog {
        id: vpnFile
        title: Translation.tr("Import a VPN")
        nameFilters: [`${Translation.tr("VPN files")} (*.conf *.ovpn)`, `${Translation.tr("All files")} (*)`]
        onAccepted: change.ask(["liminal", "system", "network", "import", FileUtils.trimFileProtocol(decodeURIComponent(selectedFile))], null, r => {
            const uuid = r.uuid;
            // It may need a user and a password: they are asked for at once.
            status.ask(["liminal", "system", "network"], null, () => {
                if (root.connectionOf(uuid)?.asksUser) options.edit(uuid);
            });
        })
    }

    SettingDialog {
        id: password
        property var network: null
        property string security: "wpa"
        readonly property bool hidden: password.network === null
        readonly property bool company: password.security === "enterprise"
        readonly property bool open_: password.security === "open"
        function ask(network) {
            password.network = network;
            password.security = network?.security === "enterprise" ? "enterprise" : "wpa";
            ssid.text = user.text = secret.text = "";
            secret.revealed = false;
            password.error = "";
            password.open();
        }
        title: password.hidden ? Translation.tr("Hidden network") : password.network.ssid
        description: password.hidden ? "" : password.company ? Translation.tr("This network asks for a user and a password") : Translation.tr("Write the password of the network")
        acceptText: Translation.tr("Connect")
        busy: joining.busy
        acceptEnabled: (!password.hidden || ssid.text.length > 0) && (password.open_ || (password.company ? user.text.length > 0 && secret.text.length > 0 : secret.text.length >= 8))
        onOpened: (password.hidden ? ssid : password.company ? user : secret).focusInput()
        onAccepted: {
            password.error = "";
            const args = ["liminal", "system", "network", "join"];
            // Of a visible network, the exact kind is already known.
            if (password.hidden) args.push("--hidden", "--security", password.security);
            else args.push("--security", password.network.security);
            if (password.company) args.push(`--user=${user.text}`);
            args.push("--", password.hidden ? ssid.text : password.network.ssid);
            joining.ask(args, password.open_ ? "" : secret.text);
        }
        SystemCommand {
            id: joining
            onDone: {
                password.close();
                secret.text = "";
                root.refresh();
            }
            onFailed: error => {
                password.error = error;
                secret.focusInput();
                root.refresh();
            }
        }
        SettingField {
            id: ssid
            visible: password.hidden
            label: Translation.tr("Name of the network")
            onAccepted: secret.visible ? secret.focusInput() : password.submit()
        }
        StyledComboBox {
            id: kind
            visible: password.hidden
            readonly property var kinds: [
                { value: "wpa", name: Translation.tr("With a password (WPA2)") },
                { value: "sae", name: Translation.tr("With a password (WPA3)") },
                { value: "enterprise", name: Translation.tr("With a user and a password") },
                { value: "open", name: Translation.tr("Open network") }
            ]
            model: kinds
            textRole: "name"
            currentIndex: kinds.findIndex(k => k.value === password.security)
            Accessible.name: Translation.tr("Security")
            onActivated: index => password.security = kinds[index].value
        }
        SettingField {
            id: user
            visible: password.company
            label: Translation.tr("User")
            onAccepted: secret.focusInput()
        }
        SettingField {
            id: secret
            visible: !password.open_
            secret: true
            label: Translation.tr("Password")
            hint: password.company ? "" : Translation.tr("At least 8 characters")
            onAccepted: password.submit()
        }
    }

    SettingDialog {
        id: options
        property var connection: null
        readonly property bool wireless: options.connection?.kind === "wifi"
        readonly property bool tunnel: options.connection?.kind === "vpn" || options.connection?.kind === "wireguard"
        property bool manual: false
        property var code: null
        function edit(uuid) {
            const c = root.connectionOf(uuid);
            if (!c) return;
            options.connection = c;
            options.error = "";
            options.code = null;
            auto_.checked = c.auto;
            options.manual = c.ip.method === "manual";
            address.text = c.ip.addresses[0] ?? "";
            gateway.text = c.ip.gateway ?? "";
            dns.text = [...c.ip.dns, ...(c.ipv6?.dns ?? [])].join(", ");
            vpnUser.text = c.user;
            vpnSecret.text = "";
            options.open();
        }
        readonly property bool addressRight: /^\d{1,3}(\.\d{1,3}){3}\/\d{1,2}$/.test(address.text.trim())
        title: options.connection?.ssid || options.connection?.name || ""
        busy: saving.busy
        acceptEnabled: !options.manual || options.addressRight
        dialogWidth: 460
        onAccepted: {
            const c = options.connection;
            const args = ["liminal", "system", "network", "edit", c.uuid, "--auto", auto_.checked ? "on" : "off", "--dns", dns.text.split(/[\s,;]+/).filter(t => t).join(",")];
            if (!options.tunnel) args.push("--method", options.manual ? "manual" : "auto");
            if (!options.tunnel && options.manual) args.push("--address", address.text.trim(), "--gateway", gateway.text.trim());
            if (c.asksUser && vpnUser.text.length > 0 && vpnSecret.text.length > 0) saving.ask(["liminal", "system", "network", "login", c.uuid, vpnUser.text], vpnSecret.text);
            saving.ask(args, null, () => {
                options.close();
                // The changes of address are applied when connecting again.
                if (c.state === "connected") root.run(c.uuid, ["liminal", "system", "network", "up", c.uuid]);
                else root.refresh();
            });
        }
        SystemCommand {
            id: saving
            onFailed: error => options.error = error
        }
        SystemCommand {
            id: qr
            onDone: result => options.code = result
            onFailed: error => options.error = error
        }

        RowLayout {
            Layout.fillWidth: true
            StyledText {
                Layout.fillWidth: true
                text: Translation.tr("Connect automatically")
                color: Appearance.colors.colOnSurface
            }
            StyledSwitch {
                id: auto_
                activeFocusOnTab: true
                Accessible.name: Translation.tr("Connect automatically")
                FocusRing { radius: height / 2 }
            }
        }
        ColumnLayout {
            visible: options.connection?.asksUser ?? false
            Layout.fillWidth: true
            spacing: 12
            SettingField { id: vpnUser; label: Translation.tr("User") }
            SettingField { id: vpnSecret; secret: true; label: Translation.tr("Password"); hint: options.connection?.secured ? Translation.tr("Leave it empty to keep the saved one") : "" }
        }
        RowLayout {
            visible: !options.tunnel
            Layout.fillWidth: true
            StyledText {
                Layout.fillWidth: true
                text: Translation.tr("IP address by hand")
                color: Appearance.colors.colOnSurface
            }
            StyledSwitch {
                checked: options.manual
                activeFocusOnTab: true
                Accessible.name: Translation.tr("IP address by hand")
                onToggled: options.manual = checked
                FocusRing { radius: height / 2 }
            }
        }
        SettingField {
            id: address
            visible: !options.tunnel && options.manual
            label: Translation.tr("IP address")
            hint: Translation.tr("For example, %1").arg("192.168.1.20/24")
            problem: text.length > 0 && !options.addressRight ? Translation.tr("Write it with its prefix, like 192.168.1.20/24") : ""
            onAccepted: options.submit()
        }
        SettingField {
            id: gateway
            visible: !options.tunnel && options.manual
            label: Translation.tr("Gateway")
            hint: Translation.tr("For example, %1").arg("192.168.1.1")
            onAccepted: options.submit()
        }
        SettingField {
            id: dns
            label: Translation.tr("DNS servers")
            placeholder: Translation.tr("Those of the network")
            hint: Translation.tr("Separated by commas, for example 1.1.1.1, 9.9.9.9")
            onAccepted: options.submit()
        }
        ColumnLayout {
            visible: options.code !== null
            Layout.fillWidth: true
            spacing: 8
            Rectangle {
                Layout.alignment: Qt.AlignHCenter
                implicitWidth: 220
                implicitHeight: 220
                radius: Appearance.rounding.small
                // A code is read in black on white, also with the dark theme.
                color: "white"
                Canvas {
                    id: codeCanvas
                    anchors.fill: parent
                    anchors.margins: 14
                    readonly property var rows: options.code?.rows ?? []
                    onRowsChanged: requestPaint()
                    onPaint: {
                        const c = getContext("2d");
                        c.reset();
                        if (rows.length === 0) return;
                        c.fillStyle = "black";
                        const size = width / rows.length;
                        rows.forEach((row, y) => [...row].forEach((dot, x) => {
                            if (dot === "1" || dot === "#") c.fillRect(Math.floor(x * size), Math.floor(y * size), Math.ceil(size), Math.ceil(size));
                        }));
                    }
                }
            }
            StyledText {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.WrapAnywhere
                textFormat: Text.PlainText
                text: options.code?.password ? Translation.tr("Password: %1").arg(options.code.password) : ""
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        RowLayout {
            spacing: 6
            SettingButton {
                visible: options.wireless && options.code === null
                symbol: "qr_code_2"
                buttonText: Translation.tr("Share")
                enabled: !qr.busy
                onClicked: qr.ask(["liminal", "system", "network", "qr", options.connection.uuid])
            }
            SettingButton {
                visible: options.wireless || options.tunnel
                symbol: "delete"
                danger: true
                buttonText: options.wireless ? Translation.tr("Forget") : Translation.tr("Delete")
                onClicked: {
                    change.ask(["liminal", "system", "network", "forget", options.connection.uuid]);
                    options.close();
                }
            }
        }
    }
}
