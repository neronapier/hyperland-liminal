pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** What can come in from the network. */
SettingPage {
    id: root
    title: Translation.tr("Firewall")
    loading: !state.loaded && state.error === ""
    errorSource: change

    readonly property bool installed: state.result?.installed ?? true
    // Not being able to read it is not the same as being off
    readonly property bool unknown: !state.loaded && state.error !== ""
    readonly property bool on: state.result?.on ?? false
    readonly property var allowed: state.result?.allowed ?? []

    SystemCommand { id: state }
    SystemCommand {
        id: change
        onDone: state.ask(["liminal", "system", "firewall"])
        onFailed: state.ask(["liminal", "system", "firewall"])
    }
    Component.onCompleted: state.ask(["liminal", "system", "firewall"])

    // What people know them by. The names are those of firewalld.
    readonly property var known: [
        { id: "kdeconnect", icon: "smartphone", name: "KDE Connect", detail: Translation.tr("Files and notifications with your phone") },
        { id: "samba", icon: "folder_shared", name: Translation.tr("Shared folders (Windows)"), detail: Translation.tr("Others open the folders you share"), search: "samba smb" },
        { id: "ipp", icon: "print", name: Translation.tr("Share printers"), detail: Translation.tr("Others print on the printers of this computer") },
        { id: "ssh", icon: "terminal", name: Translation.tr("Remote terminal (SSH)"), detail: Translation.tr("Control this computer with commands from another one") },
        { id: "rdp", icon: "desktop_windows", name: Translation.tr("Remote desktop (RDP)"), detail: Translation.tr("Use this computer from another one") },
        { id: "vnc-server", icon: "desktop_windows", name: Translation.tr("Remote desktop (VNC)"), detail: Translation.tr("Use this computer from another one") },
        { id: "steam-streaming", icon: "sports_esports", name: Translation.tr("Steam: play on another screen"), detail: "Steam Remote Play" },
        { id: "steam-lan-transfer", icon: "sports_esports", name: Translation.tr("Steam: copy games between computers"), detail: Translation.tr("Without downloading them again") },
        { id: "syncthing", icon: "sync", name: "Syncthing", detail: Translation.tr("Folders kept the same on several computers") },
        { id: "spotify-sync", icon: "music_note", name: "Spotify", detail: Translation.tr("Play music from this computer on other devices") },
        { id: "transmission-client", icon: "download", name: "Transmission", detail: Translation.tr("Torrents faster") },
        { id: "minidlna", icon: "tv", name: "DLNA", detail: Translation.tr("Videos and music on the television") },
        { id: "plex", icon: "tv", name: "Plex", detail: Translation.tr("Videos and music on the television") },
        { id: "minecraft", icon: "sports_esports", name: "Minecraft", detail: Translation.tr("Others play in your world") },
        { id: "http", icon: "public", name: Translation.tr("Web server"), detail: Translation.tr("Port %1").arg("80") },
        { id: "https", icon: "public", name: Translation.tr("Secure web server"), detail: Translation.tr("Port %1").arg("443") }
    ]
    readonly property var programs: (state.result?.listening ?? []).filter(p => !p.ports.every(x => root.allowed.some(a => a.id === x)))

    function about(rule: var): var {
        const k = root.known.find(k => k.id === rule.id);
        if (k) return k;
        if (!rule.port) return { icon: "lan", name: rule.id, detail: "" };
        const user = (state.result?.listening ?? []).find(p => p.ports.includes(rule.id));
        const [number, protocol] = rule.id.split("/");
        return { icon: "lan", name: user ? user.name : Translation.tr("Port %1").arg(number), detail: Translation.tr("Port %1").arg(`${number} (${protocol.toUpperCase()})`) };
    }

    SettingNotice {
        error: root.unknown
        text: root.unknown ? Translation.tr("The state of the firewall could not be read")
            : root.installed ? "" : Translation.tr("The firewall is not installed. Install the package firewalld to use it.")
    }

    SettingGroup {
        visible: root.installed && !root.unknown
        SettingSwitch {
            icon: root.on ? "shield" : "remove_moderator"
            title: Translation.tr("Firewall")
            subtitle: root.on ? Translation.tr("Nobody can come in from the network, except for what you allow. Going out is always possible.")
                : Translation.tr("Any device of the network can connect to the programs of this computer")
            checked: root.on
            busy: change.busy || state.busy
            onChanged: on => change.ask(["liminal", "system", "firewall", "set", on ? "on" : "off"])
        }
    }

    SettingGroup {
        visible: root.installed && root.on
        section: "allowed"
        title: Translation.tr("Allowed to come in")
        description: Translation.tr("Finding printers, scanners and other devices of the network already works without adding anything")
        actions: SettingButton {
            symbol: "add"
            buttonText: Translation.tr("Allow…")
            enabled: !change.busy
            onClicked: picker.open()
        }
        StyledText {
            visible: root.allowed.length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            wrapMode: Text.Wrap
            text: Translation.tr("Nothing. It is the safest.")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: root.allowed
            SettingRow {
                id: rule
                required property var modelData
                readonly property var info: root.about(modelData)
                icon: info.icon
                title: info.name
                subtitle: info.detail
                SettingButton {
                    symbol: "close"
                    tip: Translation.tr("Stop allowing")
                    enabled: !change.busy
                    onClicked: change.ask(["liminal", "system", "firewall", "deny", rule.modelData.id])
                }
            }
        }
    }

    SettingPicker {
        id: picker
        title: Translation.tr("What do you want to let in?")
        description: Translation.tr("Only what you need and in networks you trust")
        items: [
            ...root.programs.map(p => ({ name: p.name, detail: Translation.tr("It is waiting now"), value: p.ports })),
            ...root.known.filter(k => !root.allowed.some(a => a.id === k.id)).map(k => ({ name: k.name, search: `${k.detail} ${k.search ?? k.id}`, value: [k.id] })),
            { name: Translation.tr("Another port…"), detail: "", value: [] }
        ]
        onPicked: value => {
            if (value.length === 0) port.start();
            else change.ask(["liminal", "system", "firewall", "allow", ...value]);
        }
    }
    SettingDialog {
        id: port
        title: Translation.tr("Open a port")
        description: Translation.tr("The instructions of the program or the game say which one it needs")
        acceptText: Translation.tr("Open")
        acceptEnabled: /^\d+(-\d+)?$/.test(number.text.trim())
        property string protocol: "tcp"
        function start() {
            number.text = "";
            number.problem = "";
            port.protocol = "tcp";
            port.open();
            number.focusInput();
        }
        onAccepted: {
            const [a, b] = number.text.trim().split("-").map(Number);
            if (a < 1 || a > 65535 || (b !== undefined && (b > 65535 || b <= a))) {
                number.problem = Translation.tr("It has to be between 1 and 65535");
                return;
            }
            port.close();
            change.ask(["liminal", "system", "firewall", "allow", `${number.text.trim()}/${port.protocol}`]);
        }
        SettingField {
            id: number
            label: Translation.tr("Port or range, such as 8080 or 6881-6889")
            input.onTextEdited: problem = ""
            onAccepted: port.submit()
        }
        ConfigSelectionArray {
            currentValue: port.protocol
            options: [{ displayName: "TCP", value: "tcp" }, { displayName: "UDP", value: "udp" }]
            onSelected: value => port.protocol = value
        }
    }
}
