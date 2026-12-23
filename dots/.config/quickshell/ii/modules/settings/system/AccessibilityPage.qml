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
    property real zoom: 1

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
