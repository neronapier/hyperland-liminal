import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import qs.modules.common
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Accessibility")
    errorSource: order
    onErrorClosed: order.error = install.error = ""
    error: install.error
    property real zoom: 1

    /** `liminal system reader`: { installed, on, running } */
    readonly property var reader: readerState.result ?? ({ installed: false, on: false, running: false })
    readonly property bool sticky: inputState.result?.sticky ?? false

    SystemCommand {
        id: readerState
        Component.onCompleted: ask(["liminal", "system", "reader"])
    }
    SystemCommand {
        id: inputState
        Component.onCompleted: ask(["liminal", "system", "input"])
    }
    SystemCommand {
        id: order
        onDone: again.restart()
        onFailed: again.restart()
    }
    Timer {
        id: again
        interval: 500
        onTriggered: {
            readerState.ask(["liminal", "system", "reader"]);
            inputState.ask(["liminal", "system", "input"]);
        }
    }
    // The same as in Programs, which also tells how it goes if it is opened meanwhile.
    Process {
        id: install
        property real percent: 0
        property bool asked: false
        property string error: ""
        command: ["liminal", "apps", "install", "orca"]
        onStarted: {
            install.percent = 0;
            install.error = "";
        }
        stdout: SplitParser {
            onRead: line => {
                try {
                    const v = JSON.parse(line);
                    if (v.percent !== undefined) install.percent = Math.max(install.percent, v.percent);
                    // Closing the password is a decision, not a failure.
                    if (v.error !== undefined && !["dismissed", "cancelled"].includes(v.code)) install.error = v.error.charAt(0).toUpperCase() + v.error.slice(1);
                } catch (e) {}
            }
        }
        onExited: code => {
            // It was installed to use it.
            if (code === 0) order.ask(["liminal", "system", "reader", "set", "on"]);
            else again.restart();
        }
    }

    function gsettings(schema: string, key: string, value: string) {
        Quickshell.execDetached(["gsettings", "set", schema, key, value]);
    }
    Process {
        id: zoomState
        running: true
        command: ["hyprctl", "getoption", "-j", "cursor:zoom_factor"]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    root.zoom = JSON.parse(text).float;
                } catch (e) {}
            }
        }
    }
    // It also changes with its shortcut.
    Timer { interval: 1500; running: true; repeat: true; onTriggered: zoomState.running = true }

    SettingGroup {
        section: "vision"
        title: Translation.tr("Vision")
        SettingSlider {
            icon: "format_size"
            title: Translation.tr("Text size")
            subtitle: Translation.tr("In the interface and in the applications that respect it")
            from: 0.8
            to: 1.6
            stepSize: 0.05
            value: Config.options.appearance.textScale
            onPicked: v => {
                const scale = Math.round(v * 100) / 100;
                Config.options.appearance.textScale = scale;
                root.gsettings("org.gnome.desktop.interface", "text-scaling-factor", String(scale));
            }
        }
        SettingSwitch {
            icon: "contrast"
            title: Translation.tr("High contrast")
            subtitle: Translation.tr("Stronger texts and edges")
            checked: Config.options.appearance.highContrast
            onChanged: on => {
                Config.options.appearance.highContrast = on;
                root.gsettings("org.gnome.desktop.a11y.interface", "high-contrast", on ? "true" : "false");
            }
        }
        SettingSlider {
            icon: "search"
            title: Translation.tr("Magnifier")
            subtitle: Translation.tr("Also with Super\u00a0+ and Super\u00a0−")
            from: 1
            to: 5
            stepSize: 0.25
            value: root.zoom
            format: v => `${v.toLocaleString(Qt.locale(), "f", v % 1 ? 2 : 0)}×`
            onPicked: v => {
                root.zoom = v;
                Quickshell.execDetached(["hyprctl", "eval", `hl.config({ cursor = { zoom_factor = ${v.toFixed(2)} } })`]);
            }
        }
        SettingChoice {
            icon: "palette"
            title: Translation.tr("Color filter")
            subtitle: Translation.tr("Tells apart the colors that are confused, in the whole screen")
            choiceWidth: 260
            value: HyprlandColorFilter.current
            options: [
                { value: "", name: Translation.tr("None") },
                { value: "deuteranopia", name: Translation.tr("Weak green (deuteranopia)") },
                { value: "protanopia", name: Translation.tr("Weak red (protanopia)") },
                { value: "tritanopia", name: Translation.tr("Weak blue (tritanopia)") },
                { value: "grayscale", name: Translation.tr("Grays") }
            ]
            onPicked: value => HyprlandColorFilter.choose(value)
        }
    }
    SettingGroup {
        section: "reader"
        title: Translation.tr("Screen reader")
        SettingSwitch {
            id: readerSwitch
            visible: root.reader.installed
            // The button that had the keyboard is gone.
            onVisibleChanged: if (visible && install.asked) takeFocus()
            icon: "record_voice_over"
            title: Translation.tr("Read the screen aloud")
            subtitle: Translation.tr("Also with Ctrl + Super + Enter")
            checked: root.reader.on
            onChanged: on => order.ask(["liminal", "system", "reader", "set", on ? "on" : "off"])
        }
        SettingRow {
            visible: root.reader.installed
            icon: "tune"
            title: Translation.tr("Voice, speed and what it reads")
            SettingButton {
                buttonText: Translation.tr("Adjust")
                onClicked: Quickshell.execDetached(["orca", "--setup"])
            }
        }
        SettingRow {
            visible: !root.reader.installed
            icon: "record_voice_over"
            title: Translation.tr("Read the screen aloud")
            subtitle: install.running ? (install.percent > 0 ? Translation.tr("Installing… %1 %").arg(Math.round(install.percent)) : Translation.tr("Checking what is needed…"))
                : Translation.tr("Orca says what has the focus and what is written. It is not included: about 16 MB are downloaded.")
            SettingButton {
                visible: !install.running
                primary: true
                buttonText: Translation.tr("Install")
                onClicked: {
                    install.asked = true;
                    install.running = true;
                }
            }
        }
    }
    SettingGroup {
        section: "keys"
        title: Translation.tr("Keyboard")
        SettingSwitch {
            icon: "keyboard_command_key"
            title: Translation.tr("Sticky keys")
            subtitle: Translation.tr("Shift, Ctrl and Alt wait for the next key, without holding them. Twice in a row, they stay until pressed again.")
            checked: root.sticky
            onChanged: on => order.ask(["liminal", "system", "input", "set", "sticky", on ? "on" : "off"])
        }
    }
    SettingGroup {
        section: "motion"
        title: Translation.tr("Motion")
        SettingSwitch {
            icon: "motion_photos_off"
            title: Translation.tr("Reduce motion")
            subtitle: Translation.tr("Windows and panels appear without sliding")
            checked: Config.options.appearance.reduceMotion
            onChanged: on => {
                Config.options.appearance.reduceMotion = on;
                if (on) HyprlandConfig.set("animations:enabled", "false");
                else HyprlandConfig.reset("animations:enabled");
                root.gsettings("org.gnome.desktop.interface", "enable-animations", on ? "false" : "true");
            }
        }
    }
}
