pragma Singleton
pragma ComponentBehavior: Bound

// Took many bits from https://github.com/caelestia-dots/shell (GPLv3)

import Quickshell
import Quickshell.Io
import QtQuick
import qs.services.network

/**
 * Network service with nmcli.
 */
Singleton {
    id: root

    property bool wifi: true
    property bool ethernet: false

    property bool wifiPresent: true
    property bool wifiEnabled: false
    property bool wifiScanning: false
    readonly property list<WifiAccessPoint> wifiNetworks: []
    readonly property WifiAccessPoint active: wifiNetworks.find(n => n.active) ?? null
    readonly property list<var> friendlyWifiNetworks: [...wifiNetworks].sort((a, b) => {
        if (a.active && !b.active)
            return -1;
        if (!a.active && b.active)
            return 1;
        return b.strength - a.strength;
    })
    property string wifiStatus: "disconnected"

    property string networkName: ""
    property int networkStrength
    property string materialSymbol: root.ethernet
        ? "lan"
        : (root.wifiEnabled && root.wifiStatus === "connected")
            ? (
                (root.active?.strength ?? 0) > 83 ? "signal_wifi_4_bar" :
                (root.active?.strength ?? 0) > 67 ? "network_wifi" :
                (root.active?.strength ?? 0) > 50 ? "network_wifi_3_bar" :
                (root.active?.strength ?? 0) > 33 ? "network_wifi_2_bar" :
                (root.active?.strength ?? 0) > 17 ? "network_wifi_1_bar" :
                "signal_wifi_0_bar"
            )
            : (root.wifiStatus === "connecting")
                ? "signal_wifi_statusbar_not_connected"
                : (root.wifiStatus === "disconnected")
                    ? "wifi_find"
                    : (root.wifiStatus === "disabled")
                        ? "signal_wifi_off"
                        : "signal_wifi_bad"

    // Control
    function enableWifi(enabled = true): void {
        const cmd = enabled ? "on" : "off";
        enableWifiProc.exec(["nmcli", "radio", "wifi", cmd]);
    }

    function toggleWifi(): void {
        enableWifi(!wifiEnabled);
    }

    function rescanWifi(): void {
        wifiScanning = true;
        rescanProcess.running = true;
    }

    // What is being done with a network, by its name: the access points come and go
    property string wifiJoining: ""
    property string wifiAsking: "" // It needs a password
    property string wifiError: ""

    function connectToWifiNetwork(accessPoint: WifiAccessPoint): void {
        root.wifiError = "";
        root.wifiAsking = "";
        root.wifiJoining = accessPoint.ssid;
        savedNetworks.running = true;
    }

    function join(args: var, password = ""): void {
        joinProc.password = password;
        joinProc.stdinEnabled = true;
        joinProc.exec(["liminal", "system", "network", ...args]);
    }

    function disconnectWifiNetwork(): void {
        if (active) disconnectProc.exec(["nmcli", "connection", "down", "id", active.ssid]);
    }

    function openPublicWifiPortal() {
        Quickshell.execDetached(["xdg-open", "https://nmcheck.gnome.org/"]) // From some StackExchange thread, seems to work
    }

    function changePassword(network: WifiAccessPoint, password: string): void {
        root.wifiError = "";
        root.wifiAsking = "";
        root.wifiJoining = network.ssid;
        root.join(["join", "--", network.ssid], password);
    }

    Process {
        id: enableWifiProc
    }

    Process {
        id: savedNetworks
        command: ["liminal", "system", "network", "wifi"]
        stdout: StdioCollector {
            onStreamFinished: {
                let found = null;
                try {
                    found = JSON.parse(text).find(n => n.ssid === root.wifiJoining);
                } catch (e) {}
                if (found?.uuid)
                    return root.join(["up", found.uuid]);
                if (found?.security === "open")
                    return root.join(["join", "--security", "open", "--", found.ssid]);
                root.wifiAsking = root.wifiJoining;
                root.wifiJoining = "";
            }
        }
    }

    Process {
        id: disconnectProc
        stdout: SplitParser {
            onRead: getNetworks.running = true
        }
    }

    Process {
        id: joinProc
        property string password
        // Through the input: everybody sees the arguments
        onStarted: {
            write(`${password}\n`);
            password = "";
            stdinEnabled = false;
        }
        stderr: StdioCollector { id: joinError }
        onExited: exitCode => {
            if (exitCode !== 0) {
                const text = joinError.text.trim().split("\n").pop().replace(/^liminal: /, "");
                root.wifiError = text.charAt(0).toUpperCase() + text.slice(1);
                root.wifiAsking = root.wifiJoining;
            }
            root.wifiJoining = "";
            getNetworks.running = true;
            root.update();
        }
    }

    Process {
        id: rescanProcess
        command: ["nmcli", "dev", "wifi", "list", "--rescan", "yes"]
        stdout: SplitParser {
            onRead: {
                wifiScanning = false;
                getNetworks.running = true;
            }
        }
        onExited: root.wifiScanning = false // Without a card there is nothing to read
    }

    // Status update
    function update() {
        stateProc.again = stateProc.running; // What it is reading may be from before
        stateProc.running = true;
    }

    Process {
        id: subscriber
        running: true
        command: ["nmcli", "monitor"]
        stdout: SplitParser {
            onRead: root.update()
        }
    }

    Process {
        id: stateProc
        property bool again: false
        running: true
        onExited: {
            if (!again) return;
            again = false;
            running = true;
        }
        command: ["liminal", "system", "network", "now"]
        stdout: StdioCollector {
            onStreamFinished: {
                if (!text) return;
                const now = JSON.parse(text);
                root.ethernet = now.ethernet;
                root.wifi = now.wifi;
                root.wifiPresent = now.present;
                root.wifiStatus = now.status;
                root.wifiEnabled = now.enabled;
                root.networkName = now.name;
                root.networkStrength = now.strength;
            }
        }
    }

    Process {
        id: getNetworks
        running: true
        command: ["nmcli", "-g", "ACTIVE,SIGNAL,FREQ,SSID,BSSID,SECURITY", "d", "w"]
        environment: ({
            LANG: "C",
            LC_ALL: "C"
        })
        stdout: StdioCollector {
            onStreamFinished: {
                const allNetworks = text.trim().split("\n").map(n => {
                    // In the names, nmcli writes `:` as `\:` and `\` as `\\`
                    const net = n.replace(/\\(.)/g, (m, c) => c === ":" ? "\u0001" : c).split(":").map(f => f.replace(/\u0001/g, ":"));
                    return {
                        active: net[0] === "yes",
                        strength: parseInt(net[1]),
                        frequency: parseInt(net[2]),
                        ssid: net[3],
                        bssid: net[4] ?? "",
                        security: net[5] || ""
                    };
                }).filter(n => n.ssid && n.ssid.length > 0);

                // Group networks by SSID and prioritize connected ones
                const networkMap = new Map();
                for (const network of allNetworks) {
                    const existing = networkMap.get(network.ssid);
                    if (!existing) {
                        networkMap.set(network.ssid, network);
                    } else {
                        // Prioritize active/connected networks
                        if (network.active && !existing.active) {
                            networkMap.set(network.ssid, network);
                        } else if (!network.active && !existing.active) {
                            // If both are inactive, keep the one with better signal
                            if (network.strength > existing.strength) {
                                networkMap.set(network.ssid, network);
                            }
                        }
                        // If existing is active and new is not, keep existing
                    }
                }

                const wifiNetworks = Array.from(networkMap.values());

                const rNetworks = root.wifiNetworks;

                const destroyed = rNetworks.filter(rn => !wifiNetworks.find(n => n.frequency === rn.frequency && n.ssid === rn.ssid && n.bssid === rn.bssid));
                for (const network of destroyed)
                    rNetworks.splice(rNetworks.indexOf(network), 1).forEach(n => n.destroy());

                for (const network of wifiNetworks) {
                    const match = rNetworks.find(n => n.frequency === network.frequency && n.ssid === network.ssid && n.bssid === network.bssid);
                    if (match) {
                        match.lastIpcObject = network;
                    } else {
                        rNetworks.push(apComp.createObject(root, {
                            lastIpcObject: network
                        }));
                    }
                }
            }
        }
    }

    Component {
        id: apComp

        WifiAccessPoint {}
    }
}
