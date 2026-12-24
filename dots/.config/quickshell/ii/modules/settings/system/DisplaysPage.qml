pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import qs.modules.common
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Displays")
    loading: !status.loaded && status.error.length === 0
    errorSource: change
    error: status.error
    onErrorClosed: change.error = status.error = ""

    /** What is on the page; it is not applied until asked. */
    property var draft: []
    property string saved: ""
    property int at: 0
    property bool autoHdr: false
    readonly property var screen: root.draft[root.at] ?? null
    readonly property bool changed: root.draft.length > 0 && root.saved !== JSON.stringify(root.values(root.draft))
    readonly property int onCount: root.draft.filter(d => d.on).length

    function values(list: var): var {
        return list.map(d => ({ name: d.name, on: d.on, mode: d.mode, x: d.x, y: d.y, scale: d.scale, transform: d.transform, vrr: d.vrr, hdr: d.hdr }));
    }
    function load(result: var) {
        root.draft = result.displays;
        root.autoHdr = result.autoHdr;
        root.saved = JSON.stringify(root.values(result.displays));
        root.at = Math.min(root.at, result.displays.length - 1);
    }
    function set(changes: var) {
        root.draft = root.draft.map((d, i) => i === root.at ? Object.assign({}, d, changes) : d);
        root.settle(root.at);
    }
    /** Size on the desktop, turned and with its scale. */
    function box(d: var): var {
        const [w, h] = d.mode.split("@")[0].split("x").map(Number);
        const turned = d.transform % 2 === 1;
        return { x: d.x, y: d.y, w: Math.round((turned ? h : w) / d.scale), h: Math.round((turned ? w : h) / d.scale) };
    }
    /** Sticks a screen to the nearest edge of another: without gaps nor overlaps, the pointer always passes. */
    function settle(moved: int) {
        const all = root.draft.map(d => Object.assign({}, d));
        const on = all.filter(d => d.on);
        if (on.length > 1) {
            const me = all[moved];
            const others = on.filter(d => d !== me);
            if (me.on) {
                const m = root.box(me);
                const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
                const snap = (v, targets) => targets.find(t => Math.abs(t - v) < 60) ?? v;
                const options = [];
                for (const other of others) {
                    const o = root.box(other);
                    const y = clamp(snap(m.y, [o.y, o.y + o.h - m.h]), o.y - m.h + 1, o.y + o.h - 1);
                    const x = clamp(snap(m.x, [o.x, o.x + o.w - m.w]), o.x - m.w + 1, o.x + o.w - 1);
                    options.push({ x: o.x + o.w, y: y }, { x: o.x - m.w, y: y }, { x: x, y: o.y + o.h }, { x: x, y: o.y - m.h });
                }
                const free = p => others.every(other => {
                    const o = root.box(other);
                    return p.x >= o.x + o.w || p.x + m.w <= o.x || p.y >= o.y + o.h || p.y + m.h <= o.y;
                });
                const far = p => Math.hypot(p.x - m.x, p.y - m.y);
                const best = options.filter(free).sort((a, b) => far(a) - far(b))[0];
                if (best) Object.assign(me, best);
            }
        }
        const x = Math.min(...on.map(d => d.x)), y = Math.min(...on.map(d => d.y));
        for (const d of on) {
            d.x -= x;
            d.y -= y;
        }
        root.draft = all;
    }
    function rateText(rate: real): string {
        return `${Number(rate.toFixed(2)).toLocaleString(Qt.locale(), "f", rate % 1 > 0.005 && rate % 1 < 0.995 ? 2 : 0)} Hz`;
    }

    SystemCommand {
        id: status
        Component.onCompleted: ask(["liminal", "system", "displays"])
        onDone: result => root.load(result)
    }
    SystemCommand {
        id: change
        onFailed: status.ask(["liminal", "system", "displays"])
    }
    // Another screen has been connected or removed.
    Connections {
        target: Quickshell
        function onScreensChanged() {
            if (!confirm.visible && !change.busy) status.ask(["liminal", "system", "displays"]);
        }
    }

    SettingGroup {
        visible: root.draft.length > 1
        title: Translation.tr("Arrangement")
        description: Translation.tr("Drag each screen to where it is on the desk. With the keyboard, use the arrows.")
        Item {
            id: stage
            Layout.fillWidth: true
            Layout.margins: 12
            implicitHeight: 230
            readonly property var boxes: root.draft.filter(d => d.on).map(d => root.box(d))
            readonly property real fullWidth: Math.max(1, ...boxes.map(b => b.x + b.w))
            readonly property real fullHeight: Math.max(1, ...boxes.map(b => b.y + b.h))
            readonly property real ratio: Math.min((width - 80) / fullWidth, (height - 40) / fullHeight, 0.16)
            readonly property real originX: (width - fullWidth * ratio) / 2
            readonly property real originY: (height - fullHeight * ratio) / 2
            Repeater {
                model: root.draft.length
                Rectangle {
                    id: tile
                    required property int index
                    readonly property var display: root.draft[index]
                    readonly property var geometry: root.box(display)
                    readonly property bool selected: root.at === index
                    visible: display.on
                    // While dragging, the mouse says where it is.
                    x: drag.active ? drag.fromX + drag.translation.x : stage.originX + geometry.x * stage.ratio
                    y: drag.active ? drag.fromY + drag.translation.y : stage.originY + geometry.y * stage.ratio
                    width: geometry.w * stage.ratio - 3
                    height: geometry.h * stage.ratio - 3
                    z: drag.active ? 2 : selected ? 1 : 0
                    radius: Appearance.rounding.verysmall
                    color: selected ? Appearance.colors.colPrimaryContainer : Appearance.colors.colSurfaceContainerHighest
                    border.width: selected ? 2 : 1
                    border.color: selected ? Appearance.colors.colPrimary : Appearance.colors.colOutline
                    activeFocusOnTab: true
                    Accessible.role: Accessible.Button
                    Accessible.name: display.title
                    onActiveFocusChanged: if (activeFocus) root.at = index
                    function nudge(dx: int, dy: int) {
                        root.at = index;
                        const others = stage.boxes.length > 1 ? 1 : 0;
                        root.draft = root.draft.map((d, i) => i === index ? Object.assign({}, d, { x: d.x + dx * others * geometry.w, y: d.y + dy * others * geometry.h }) : d);
                        root.settle(index);
                    }
                    Keys.onLeftPressed: nudge(-1, 0)
                    Keys.onRightPressed: nudge(1, 0)
                    Keys.onUpPressed: nudge(0, -1)
                    Keys.onDownPressed: nudge(0, 1)
                    StyledText {
                        anchors.centerIn: parent
                        width: parent.width - 12
                        horizontalAlignment: Text.AlignHCenter
                        elide: Text.ElideRight
                        text: tile.display.title
                        color: tile.selected ? Appearance.colors.colOnPrimaryContainer : Appearance.colors.colOnSurface
                    }
                    HoverHandler { cursorShape: drag.active ? Qt.ClosedHandCursor : Qt.OpenHandCursor }
                    TapHandler { onTapped: root.at = tile.index }
                    DragHandler {
                        id: drag
                        property real fromX
                        property real fromY
                        target: null
                        onActiveChanged: {
                            if (active) {
                                root.at = tile.index;
                                return;
                            }
                            const [x, y] = [fromX + lastX, fromY + lastY];
                            root.draft = root.draft.map((d, i) => i === tile.index ? Object.assign({}, d, { x: Math.round((x - stage.originX) / stage.ratio), y: Math.round((y - stage.originY) / stage.ratio) }) : d);
                            root.settle(tile.index);
                        }
                        // `translation` goes back to zero before `active` changes.
                        property real lastX
                        property real lastY
                        onTranslationChanged: if (active) {
                            lastX = translation.x;
                            lastY = translation.y;
                        }
                        onGrabChanged: (transition, point) => {
                            if (transition === PointerDevice.GrabPassive) {
                                fromX = stage.originX + tile.geometry.x * stage.ratio;
                                fromY = stage.originY + tile.geometry.y * stage.ratio;
                            }
                        }
                    }
                }
            }
        }
        SettingRow {
            visible: root.onCount < root.draft.length
            title: Translation.tr("Turned off")
            Repeater {
                model: root.draft.length
                SettingButton {
                    required property int index
                    visible: !(root.draft[index]?.on ?? true)
                    buttonText: root.draft[index]?.title ?? ""
                    onClicked: root.at = index
                }
            }
        }
    }

    SettingGroup {
        visible: root.screen !== null
        section: "screen"
        title: root.screen?.title ?? ""
        description: root.screen && root.screen.title !== root.screen.name ? root.screen.name : ""
        SettingSwitch {
            visible: root.draft.length > 1
            icon: "desktop_windows"
            title: Translation.tr("Use this screen")
            enabled: root.onCount > 1 || !(root.screen?.on ?? true)
            checked: root.screen?.on ?? false
            onChanged: on => {
                const right = Math.max(0, ...root.draft.filter(d => d.on).map(d => root.box(d)).map(b => b.x + b.w));
                root.set(on ? { on: true, x: right, y: 0 } : { on: false });
            }
        }
        SettingChoice {
            icon: "aspect_ratio"
            title: Translation.tr("Resolution")
            enabled: root.screen?.on ?? false
            readonly property string size: (root.screen?.mode ?? "").split("@")[0]
            value: size
            options: {
                const all = (root.screen?.sizes ?? []).map(s => ({ value: `${s.width}x${s.height}`, name: `${s.width} × ${s.height}` }));
                // A virtual screen has the size it was given, without a list.
                return size.length === 0 || all.some(o => o.value === size) ? all : [{ value: size, name: size.replace("x", " × ") }, ...all];
            }
            onPicked: value => {
                const s = root.screen.sizes.find(s => `${s.width}x${s.height}` === value);
                const scale = s.scales.reduce((a, b) => Math.abs(b - root.screen.scale) < Math.abs(a - root.screen.scale) ? b : a);
                root.set({ mode: `${value}@${s.rates[0].toFixed(2)}`, scale: scale });
            }
        }
        SettingChoice {
            id: rates
            icon: "speed"
            title: Translation.tr("Refresh rate")
            enabled: root.screen?.on ?? false
            readonly property var size: (root.screen?.sizes ?? []).find(s => root.screen.mode.startsWith(`${s.width}x${s.height}@`))
            readonly property real now: Number((root.screen?.mode ?? "@60").split("@")[1])
            readonly property var all: size?.rates ?? []
            // What the screen says and what it is running at differ in thousandths.
            readonly property real nearest: all.length > 0 && Math.abs(all.reduce((a, b) => Math.abs(b - now) < Math.abs(a - now) ? b : a) - now) < 0.02 ? all.reduce((a, b) => Math.abs(b - now) < Math.abs(a - now) ? b : a) : now
            value: nearest
            options: (all.includes(nearest) ? all : [nearest, ...all]).map(r => ({ value: r, name: root.rateText(r) }))
            onPicked: value => root.set({ mode: `${root.screen.mode.split("@")[0]}@${value.toFixed(2)}` })
        }
        SettingChoice {
            icon: "zoom_in"
            title: Translation.tr("Scale")
            subtitle: Translation.tr("Size of everything that is shown on this screen")
            enabled: root.screen?.on ?? false
            readonly property var all: rates.size?.scales ?? [1]
            readonly property real now: root.screen?.scale ?? 1
            readonly property real nearest: all.find(s => Math.abs(s - now) < 0.01) ?? now
            value: nearest
            options: (all.includes(nearest) ? all : [...all, nearest].sort((a, b) => a - b)).map(s => ({ value: s, name: `${Math.round(s * 100)} %` }))
            onPicked: value => root.set({ scale: value })
        }
        SettingChoice {
            icon: "screen_rotation"
            title: Translation.tr("Rotation")
            enabled: root.screen?.on ?? false
            value: (root.screen?.transform ?? 0) % 4
            options: [
                { value: 0, name: Translation.tr("Not rotated") },
                { value: 1, name: Translation.tr("90° to the left") },
                { value: 3, name: Translation.tr("90° to the right") },
                { value: 2, name: Translation.tr("Upside down") }
            ]
            onPicked: value => root.set({ transform: value })
        }
        SettingSwitch {
            visible: root.screen?.vrrCapable ?? false
            icon: "animation"
            title: Translation.tr("Variable refresh rate")
            subtitle: Translation.tr("Smoother games, on screens with FreeSync or G-Sync")
            checked: root.screen?.vrr ?? false
            onChanged: on => root.set({ vrr: on })
        }
        SettingSwitch {
            visible: root.screen?.hdrCapable ?? false
            icon: "hdr_on"
            title: "HDR"
            subtitle: Translation.tr("More brightness and more colors in the games and videos made for it")
            enabled: root.screen?.on ?? false
            checked: root.screen?.hdr ?? false
            onChanged: on => root.set({ hdr: on })
        }
        SettingSwitch {
            // Of all the screens, and it does not wait for “Apply”.
            visible: root.draft.some(d => d.hdrCapable)
            icon: "hdr_auto"
            title: Translation.tr("Change to HDR in full screen")
            subtitle: Translation.tr("Only with games and videos made for it. Some HDMI screens go black for a moment or change their colors.")
            checked: root.autoHdr
            onChanged: on => {
                root.autoHdr = on;
                if (on) HyprlandConfig.set("render:cm_auto_hdr", 1);
                else HyprlandConfig.reset("render:cm_auto_hdr");
            }
        }
        SettingRow {
            visible: root.changed
            title: Translation.tr("The changes have not been applied yet")
            SettingButton {
                buttonText: Translation.tr("Discard")
                onClicked: status.ask(["liminal", "system", "displays"])
            }
            SettingButton {
                primary: true
                enabled: !change.busy
                buttonText: Translation.tr("Apply")
                onClicked: change.ask(["liminal", "system", "displays", "try"], JSON.stringify(root.values(root.draft)), result => confirm.start(result.seconds))
            }
        }
    }

    SettingGroup {
        id: turning
        section: "turn"
        readonly property bool ready: status.result?.follower ?? false
        visible: (status.result?.sensor ?? false) && root.draft.some(d => d.builtin)
        title: Translation.tr("Automatic rotation")
        PackageJob {
            id: job
            onDone: {
                followNow.running = true;
                status.ask(["liminal", "system", "displays"]);
            }
        }
        Process {
            id: followNow
            command: ["qs", "-p", Quickshell.shellPath("shell.qml"), "ipc", "call", "autoRotation", "start"]
        }
        SettingSwitch {
            icon: "screen_rotation_alt"
            title: Translation.tr("Turn the screen by itself")
            subtitle: turning.ready ? Translation.tr("As you hold the computer") : Translation.tr("A small program has to be installed to read the sensor")
            enabled: turning.ready
            checked: turning.ready && Config.options.screen.autoRotate
            onChanged: on => Config.options.screen.autoRotate = on
        }
        SettingRow {
            visible: !turning.ready
            icon: "download"
            title: Translation.tr("Program to read the sensor")
            SettingButton {
                enabled: !job.busy
                buttonText: Translation.tr("Install")
                onClicked: job.install(["iio-sensor-proxy"], false)
            }
        }
        PackageProgress { job: job }
    }

    SettingGroup {
        section: "night"
        title: Translation.tr("Night light")
        description: Translation.tr("Warmer colors, with less blue light, to rest your eyes and sleep better")
        SettingSwitch {
            id: nightNow
            icon: "nightlight"
            title: Translation.tr("On now")
            property bool active: false
            checked: active
            busy: nightSet.running
            onChanged: on => nightSet.exec(["qs", "-p", Quickshell.shellPath("shell.qml"), "ipc", "call", "nightLight", "set", on ? "true" : "false"])
            Process {
                id: nightState
                running: true
                command: ["qs", "-p", Quickshell.shellPath("shell.qml"), "ipc", "call", "nightLight", "active"]
                stdout: StdioCollector { onStreamFinished: nightNow.active = text.trim() === "on" }
            }
            Process { id: nightSet; onExited: nightState.running = true }
            Timer { interval: 3000; running: true; repeat: true; onTriggered: nightState.running = true }
        }
        SettingSwitch {
            icon: "routine"
            title: Translation.tr("Turn on by itself at night")
            checked: Config.options.light.night.automatic
            onChanged: on => {
                Config.options.light.night.automatic = on;
                nightState.running = true;
            }
        }
        SettingRow {
            visible: Config.options.light.night.automatic
            icon: "schedule"
            title: Translation.tr("Hours")
            subtitle: Translation.tr("From %1 to %2").arg(DateTime.clockText(Config.options.light.night.from)).arg(DateTime.clockText(Config.options.light.night.to))
            clickable: true
            onClicked: {
                nightFrom.time = Config.options.light.night.from.padStart(5, "0");
                nightTo.time = Config.options.light.night.to.padStart(5, "0");
                hours.open();
            }
        }
        SettingSlider {
            icon: "thermostat"
            title: Translation.tr("Warmth")
            from: 0
            to: 1
            stepSize: 0.05
            value: (6500 - Config.options.light.night.colorTemperature) / 4500
            onPicked: v => Config.options.light.night.colorTemperature = Math.round((6500 - v * 4500) / 50) * 50
        }
    }

    SettingDialog {
        id: hours
        title: Translation.tr("Hours of the night light")
        dialogWidth: 360
        onAccepted: {
            Config.options.light.night.from = nightFrom.time;
            Config.options.light.night.to = nightTo.time;
            hours.close();
        }
        GridLayout {
            Layout.alignment: Qt.AlignHCenter
            columns: 2
            columnSpacing: 20
            rowSpacing: 12
            StyledText { text: Translation.tr("From"); color: Appearance.colors.colOnSurface }
            TimeField { id: nightFrom }
            StyledText { text: Translation.tr("To"); color: Appearance.colors.colOnSurface }
            TimeField { id: nightTo }
        }
    }

    SettingDialog {
        id: confirm
        property int remaining: 15
        property bool kept: false
        function start(seconds) {
            confirm.remaining = seconds;
            confirm.kept = false;
            confirm.open();
        }
        title: Translation.tr("Keep the changes?")
        description: Translation.tr("If you do nothing, in %1 s everything will be as before").arg(confirm.remaining)
        acceptText: Translation.tr("Keep")
        cancelText: Translation.tr("Go back")
        onAccepted: {
            confirm.kept = true;
            confirm.close();
            change.ask(["liminal", "system", "displays", "keep"], null, () => status.ask(["liminal", "system", "displays"]));
        }
        onClosed: {
            if (confirm.kept) return;
            change.ask(["liminal", "system", "displays", "undo"], null, () => status.ask(["liminal", "system", "displays"]));
        }
        Timer {
            interval: 1000
            repeat: true
            running: confirm.visible
            onTriggered: if (--confirm.remaining <= 0) confirm.close()
        }
    }
}
