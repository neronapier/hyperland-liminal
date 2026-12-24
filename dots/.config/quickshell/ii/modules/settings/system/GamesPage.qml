pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.models.hyprland
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Games")
    loading: root.info === null && root.error.length === 0
    errorSource: order
    onErrorClosed: root.error = ""

    /** What `liminal system games watch` says, always up to date. */
    property var info: null
    readonly property var job: root.info?.job ?? null
    readonly property bool installing: root.job?.state === "running"
    /** Also while the password is typed. */
    readonly property bool working: root.installing || order.running
    /** The result that has already been read. */
    property int seen: 0
    readonly property bool ended: !root.working && root.job !== null && root.job.id !== root.seen

    readonly property string failure: {
        if (!root.ended || root.job.state !== "failed") return "";
        const texts = {
            "offline": Translation.tr("There is no Internet. Connect and try again: what was already downloaded is kept."),
            "space": Translation.tr("There is not enough space: %1 are needed and %2 are free.").arg(root.size(root.job.need ?? 0)).arg(root.size(root.job.free ?? 0)),
            "boot-space": Translation.tr("There is no space left in the boot partition. Nothing has been changed."),
            "busy": Translation.tr("Another program is installing or updating. Wait for it to finish and try again."),
            "repository": Translation.tr("The driver for this card is in the Liminal OS repository, which is not answering or is not available yet. The free one is still in use."),
            "build": Translation.tr("The driver could not be prepared for the kernel of this system, and it has been removed. The free one is still in use."),
            "card": Translation.tr("No card in this computer uses that driver."),
            "download": Translation.tr("The download was cut off. Try again: what was already downloaded is kept.")
        };
        return texts[root.job.error] ?? Translation.tr("It could not be finished. The system is still able to start. %1").arg(root.job.detail ?? "").trim();
    }

    function size(bytes: real): string {
        return StringUtils.size(bytes);
    }
    function install(what: string) {
        root.seen = root.job?.id ?? root.seen;
        order.ask(["liminal", "system", "games", "install", what]);
    }

    Process {
        id: watcher
        running: true
        command: ["liminal", "system", "games", "watch"]
        stdout: SplitParser {
            onRead: line => {
                try {
                    root.info = JSON.parse(line);
                } catch (e) {
                    root.error = Translation.tr("Something went wrong");
                }
            }
        }
        onExited: if (root.info === null) root.error = Translation.tr("Something went wrong")
    }
    // Why it failed is in the state, except when it did not even begin.
    SystemCommand {
        id: order
        onFailed: error => {
            order.error = order.denied ? Translation.tr("Nothing has been changed: permission is needed") : "";
            if (!order.denied) unexplained.restart();
        }
    }
    Timer {
        id: unexplained
        interval: 1200
        onTriggered: if (!root.ended) root.error = Translation.tr("Something went wrong")
    }
    SystemCommand {
        id: cancelling
        onFailed: error => root.error = error
    }

    SettingNotice {
        error: true
        text: root.failure
        SettingButton {
            buttonText: Translation.tr("Try again")
            onClicked: root.job.remove ? removing.open() : root.install(root.job.what)
        }
        SettingButton {
            symbol: "close"
            tip: Translation.tr("Close")
            onClicked: root.seen = root.job.id
        }
    }
    SettingNotice {
        icon: "restart_alt"
        text: root.info?.restart && !root.working ? Translation.tr("Restart the computer to finish. Until then everything goes on as before.") : ""
        SettingButton {
            primary: true
            buttonText: Translation.tr("Restart…")
            onClicked: restarting.open()
        }
    }

    /** How far it is. */
    component Progress: ColumnLayout {
        id: bar
        // Under the text of its row.
        Layout.leftMargin: 54
        Layout.rightMargin: 12
        Layout.bottomMargin: 10
        readonly property string step: root.job?.step ?? "prepare"
        Layout.fillWidth: true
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
                text: bar.step === "download" ? Translation.tr("Downloading: %1 of %2").arg(root.size(root.job?.got ?? 0)).arg(root.size(root.job?.total ?? 0))
                    : bar.step === "waiting" ? Translation.tr("Waiting for another program to finish installing…")
                    : bar.step === "install" ? Translation.tr("Installing. Do not turn off the computer.")
                    : Translation.tr("Checking what is needed…")
            }
            SettingButton {
                visible: root.job?.cancellable ?? false
                enabled: !cancelling.busy
                buttonText: Translation.tr("Cancel")
                onClicked: cancelling.ask(["liminal", "apps", "cancel"])
            }
        }
    }

    SettingGroup {
        section: "card"
        title: (root.info?.cards.length ?? 0) > 1 ? Translation.tr("Graphics cards") : Translation.tr("Graphics card")
        SettingRow {
            visible: root.info?.cards.length === 0
            icon: "developer_board_off"
            title: Translation.tr("No graphics card has been found")
        }
        Repeater {
            model: ScriptModel { values: root.info?.cards ?? []; objectProp: "id" }
            ColumnLayout {
                id: card
                required property var modelData
                readonly property bool active: root.installing && root.job.what === "nvidia" && card.modelData.kind.startsWith("nvidia")
                readonly property string driver: card.modelData.module === "nvidia" ? Translation.tr("NVIDIA driver %1").arg(root.info.driver.loaded ?? "")
                    : card.modelData.module.length > 0 ? Translation.tr("Free driver, included in the system (%1)").arg(card.modelData.module)
                    : Translation.tr("No driver in use")
                Layout.fillWidth: true
                spacing: 0
                SettingRow {
                    icon: "developer_board"
                    title: card.modelData.name || card.modelData.id
                    subtitle: {
                        const role = root.info.hybrid ? (card.modelData.main ? Translation.tr("Draws the screen") : Translation.tr("For the games")) + " · " : "";
                        const state = {
                            "missing": Translation.tr("Install the NVIDIA driver: without it, games and videos are slower."),
                            "restart": Translation.tr("The new driver will be used after restarting."),
                            "failed": card.modelData.module === "nouveau" ? Translation.tr("The NVIDIA driver is installed, but it does not work with this kernel. Meanwhile the free one is used.") : Translation.tr("The NVIDIA driver is installed, but it has not started."),
                            "unpublished": Translation.tr("NVIDIA has a faster driver for this card, but the Liminal OS repository does not offer it yet. The free one gives image and video, but demanding games will be slow."),
                            "legacy": Translation.tr("NVIDIA no longer includes this card in its driver. The free one gives image and video, but demanding games will be slow."),
                            "blocked": Translation.tr("The driver installed is not for this card and prevents using the free one. Remove it.")
                        }[card.modelData.state];
                        return role + card.driver + (state ? "\n" + state : "");
                    }
                    SettingButton {
                        visible: ["missing", "failed"].includes(card.modelData.state) && !card.active
                        enabled: !root.working
                        primary: true
                        buttonText: card.modelData.state === "failed" ? Translation.tr("Repair") : Translation.tr("Install driver")
                        onClicked: root.install("nvidia")
                    }
                    SettingButton {
                        visible: card.modelData.state === "blocked" && !card.active
                        enabled: !root.working
                        primary: true
                        buttonText: Translation.tr("Remove")
                        onClicked: removing.open()
                    }
                    SettingButton {
                        visible: card.modelData.state === "ready" && card.modelData.kind.startsWith("nvidia") && !card.active
                        enabled: !root.working
                        danger: true
                        buttonText: Translation.tr("Remove driver")
                        onClicked: removing.open()
                    }
                }
                Progress { visible: card.active }
            }
        }
        SettingRow {
            id: spare
            readonly property bool active: root.installing && root.job.what === "nvidia"
            visible: root.info?.driver.extra ?? false
            icon: "inventory_2"
            title: Translation.tr("NVIDIA driver %1").arg(root.info?.driver.version ?? "")
            subtitle: Translation.tr("It is installed, but no card in this computer needs it")
            SettingButton {
                visible: !spare.active
                enabled: !root.working
                buttonText: Translation.tr("Remove")
                onClicked: removing.open()
            }
        }
        Progress { visible: spare.visible && spare.active }
    }

    SettingGroup {
        section: "play"
        title: Translation.tr("To play")
        SettingRow {
            id: steam
            readonly property bool active: root.installing && root.job.what === "games"
            readonly property bool whole: root.info?.missing.length === 0
            icon: "sports_esports"
            title: "Steam"
            subtitle: opening.running ? Translation.tr("Opening… The first time it updates itself, and takes about a minute.")
                : steam.whole ? Translation.tr("With Proton, which runs Windows games")
                : root.info?.steam ? Translation.tr("Something is missing for the games to run well")
                : Translation.tr("The game store and Proton, which runs Windows games. It also adds the tools to play better and what controllers need.")
            SettingButton {
                visible: !steam.whole && !steam.active
                enabled: !root.working
                primary: true
                buttonText: root.info?.steam ? Translation.tr("Install the rest") : Translation.tr("Install")
                onClicked: root.install("games")
            }
            SettingButton {
                visible: root.info?.steam ?? false
                enabled: !steam.active && !opening.running
                buttonText: Translation.tr("Open")
                // Through its entry, which with two cards chooses the powerful one.
                onClicked: {
                    Quickshell.execDetached(["gtk-launch", "steam"]);
                    // Already open, it only comes to the front.
                    opening.interval = ToplevelManager.toplevels.values.some(w => w.appId === "steam") ? 1500 : 60000;
                    opening.start();
                }
                // Until then nothing says that it is on its way.
                Timer {
                    id: opening
                    interval: 60000
                }
                Connections {
                    target: ToplevelManager.toplevels
                    function onObjectInsertedPost(window) {
                        if (window.appId === "steam" || window.title === "Steam") opening.stop();
                    }
                }
            }
        }
        Progress { visible: steam.active }
        Repeater {
            model: [
                { name: "gamemode", title: "GameMode", icon: "speed", copy: "",
                    text: root.info?.gamemode ?? true ? Translation.tr("Gives priority to the game. It turns on by itself when you open one.") : Translation.tr("Gives priority to the game. It will start working the next time you log in.") },
                { name: "mangohud", title: "MangoHud", icon: "monitoring", copy: "mangohud %command%", text: Translation.tr("Shows the frames per second and the temperatures over the game") },
                { name: "gamescope", title: "Gamescope", icon: "aspect_ratio", copy: "gamescope -f -- %command%", text: Translation.tr("Puts the game in a screen of its own, to change its size or resolution") }
            ].filter(t => (root.info?.parts ?? []).some(p => p.name === t.name && p.installed))
            SettingRow {
                id: tool
                required property var modelData
                icon: tool.modelData.icon
                title: tool.modelData.title
                subtitle: tool.modelData.text
                SettingButton {
                    property bool copied: false
                    visible: tool.modelData.copy.length > 0
                    symbol: copied ? "check" : "content_copy"
                    buttonText: copied ? Translation.tr("Copied") : Translation.tr("Copy")
                    tip: tool.modelData.copy
                    Accessible.name: `${Translation.tr("Copy")}: ${tool.modelData.title}`
                    onClicked: {
                        Quickshell.clipboardText = tool.modelData.copy;
                        copied = true;
                        forget.restart();
                    }
                    Timer {
                        id: forget
                        interval: 1500
                        onTriggered: parent.copied = false
                    }
                }
            }
        }
        StyledText {
            visible: root.info?.steam ?? false
            Layout.fillWidth: true
            Layout.leftMargin: 16
            Layout.rightMargin: 16
            Layout.topMargin: 4
            Layout.bottomMargin: 12
            wrapMode: Text.Wrap
            font.pixelSize: Appearance.font.pixelSize.smallie
            color: Appearance.colors.colOnSurfaceVariant
            text: Translation.tr("To use MangoHud or Gamescope, paste it in Steam: Properties of the game, Launch options.")
        }
    }

    SettingGroup {
        section: "controllers"
        title: Translation.tr("Controllers")
        SettingRow {
            visible: (root.info?.controllers.length ?? 0) === 0
            icon: "stadia_controller"
            title: Translation.tr("None connected")
            subtitle: Translation.tr("Those of Xbox, PlayStation and Nintendo work by cable or Bluetooth")
            SettingButton {
                buttonText: Translation.tr("Bluetooth")
                onClicked: Quickshell.execDetached(["liminal", "settings", "bluetooth"])
            }
        }
        Repeater {
            model: root.info?.controllers ?? []
            SettingRow {
                required property string modelData
                icon: "stadia_controller"
                title: modelData
                subtitle: Translation.tr("Connected")
            }
        }
    }

    SettingGroup {
        section: "delay"
        title: Translation.tr("While playing")
        SettingSwitch {
            icon: "bolt"
            title: Translation.tr("Less delay in full screen")
            subtitle: Translation.tr("Each frame is shown as soon as it is ready. In fast movements a horizontal cut may be seen.")
            checked: ["true", "1"].includes(`${tearing.value}`)
            onChanged: on => tearing.setValue(on)
            HyprlandConfigOption {
                id: tearing
                key: "general:allow_tearing"
            }
        }
    }

    SettingDialog {
        id: removing
        title: Translation.tr("Remove the NVIDIA driver?")
        description: (root.info?.cards ?? []).some(c => ["nvidia", "nvidia-580"].includes(c.kind)) ? Translation.tr("The computer will use the free one after restarting. Games will be slower.") : Translation.tr("No card in this computer uses it. It can be installed again from here.")
        acceptText: Translation.tr("Remove")
        danger: true
        onAccepted: {
            root.seen = root.job?.id ?? root.seen;
            order.ask(["liminal", "system", "games", "remove", "nvidia"]);
            removing.close();
        }
    }
    SettingDialog {
        id: restarting
        title: Translation.tr("Restart now?")
        description: Translation.tr("Save what you have open first")
        acceptText: Translation.tr("Restart")
        onAccepted: Quickshell.execDetached(["systemctl", "reboot", "--no-wall"])
    }
}
