pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Keyboard and mouse")
    loading: !status.loaded && status.error.length === 0
    errorSource: change
    error: status.error
    onErrorClosed: change.error = status.error = ""

    readonly property var info: status.result ?? ({ layouts: [] })
    property var known: []
    readonly property string mine: root.info.layouts.map(l => root.key(l)).join(",")

    function key(layout: var): string {
        return layout.variant ? `${layout.layout}:${layout.variant}` : layout.layout;
    }
    function nameOf(key: string): string {
        return root.known.find(k => root.key(k) === key)?.name ?? key;
    }
    function set(name: string, value: var) {
        change.ask(["liminal", "system", "input", "set", name, String(value)]);
    }
    function setLayouts(keys: var) {
        root.set("layouts", keys.join(","));
        // Two layouts without keys to change between them would be of no use.
        if (keys.length > 1 && !root.info.switch) root.set("switch", "grp:alt_shift_toggle");
    }

    SystemCommand {
        id: status
        Component.onCompleted: ask(["liminal", "system", "input"])
    }
    SystemCommand {
        id: list
        Component.onCompleted: ask(["liminal", "system", "input", "layouts"])
        onDone: result => root.known = result
    }
    SystemCommand {
        id: change
        // Hyprland takes a moment to read its file again.
        onDone: again.restart()
        onFailed: again.restart()
    }
    Timer {
        id: again
        interval: 350
        onTriggered: status.ask(["liminal", "system", "input"])
    }

    SettingGroup {
        section: "layouts"
        title: Translation.tr("Keyboard layouts")
        actions: SettingButton {
            symbol: "add"
            buttonText: Translation.tr("Add")
            enabled: root.info.layouts.length < 4 && root.known.length > 0
            onClicked: picker.open()
        }
        Repeater {
            model: ScriptModel { values: root.info.layouts.map(l => root.key(l)) }
            SettingRow {
                id: layout
                required property string modelData
                required property int index
                icon: "keyboard"
                title: root.nameOf(modelData)
                subtitle: index === 0 && root.info.layouts.length > 1 ? Translation.tr("The one used at the start") : ""
                SettingButton {
                    visible: layout.index > 0
                    symbol: "arrow_upward"
                    tip: Translation.tr("Move up")
                    onClicked: {
                        const keys = root.mine.split(",");
                        [keys[layout.index - 1], keys[layout.index]] = [keys[layout.index], keys[layout.index - 1]];
                        root.setLayouts(keys);
                    }
                }
                SettingButton {
                    visible: root.info.layouts.length > 1
                    symbol: "delete"
                    tip: Translation.tr("Remove %1").arg(layout.title)
                    onClicked: root.setLayouts(root.mine.split(",").filter((k, i) => i !== layout.index))
                }
            }
        }
        SettingChoice {
            visible: root.info.layouts.length > 1
            icon: "swap_horiz"
            title: Translation.tr("Keys to change the layout")
            value: root.info.switch || "none"
            options: [
                { value: "none", name: Translation.tr("No shortcut") },
                { value: "grp:alt_shift_toggle", name: Translation.tr("Alt + Shift") },
                { value: "grp:ctrl_shift_toggle", name: Translation.tr("Ctrl + Shift") },
                { value: "grp:ctrl_alt_toggle", name: Translation.tr("Ctrl + Alt") },
                { value: "grp:shifts_toggle", name: Translation.tr("Both Shift keys") },
                { value: "grp:caps_toggle", name: Translation.tr("Caps Lock") },
                { value: "grp:menu_toggle", name: Translation.tr("Menu key") }
            ]
            onPicked: value => root.set("switch", value)
        }
        SettingRow {
            icon: "login"
            title: Translation.tr("Use them on the login screen too")
            subtitle: login.said
            SettingButton {
                buttonText: Translation.tr("Apply")
                enabled: !login.busy
                onClicked: login.ask(["liminal", "system", "input", "login"])
            }
            SystemCommand {
                id: login
                property string said: ""
                onDone: said = Translation.tr("Done: it will be seen at the next start")
                onFailed: error => change.error = error
            }
        }
        SettingRow {
            title: Translation.tr("Try the keyboard here")
            below: SettingField {
                placeholder: "áéíóú ñ ¿? @ # € { }"
                input.Accessible.name: Translation.tr("Try the keyboard here")
            }
        }
    }

    SettingGroup {
        section: "keys"
        title: Translation.tr("Keys")
        SettingSlider {
            icon: "hourglass_empty"
            title: Translation.tr("Wait before repeating")
            from: 150
            to: 1000
            stepSize: 10
            value: root.info.repeatDelay ?? 250
            format: v => `${Math.round(v)} ms`
            onPicked: v => root.set("repeatDelay", Math.round(v))
        }
        SettingSlider {
            icon: "repeat"
            title: Translation.tr("Key repeat")
            subtitle: Translation.tr("Times per second")
            from: 5
            to: 70
            stepSize: 1
            value: root.info.repeatRate ?? 35
            format: v => `${Math.round(v)}`
            onPicked: v => root.set("repeatRate", Math.round(v))
        }
        SettingSwitch {
            icon: "dialpad"
            title: Translation.tr("Numeric keypad on at the start")
            checked: root.info.numlock ?? false
            onChanged: on => root.set("numlock", on ? "on" : "off")
        }
    }

    component Scroll: SettingSlider {
        icon: "swap_vert"
        title: Translation.tr("Scroll speed")
        from: 0.2
        to: 3
        stepSize: 0.1
        format: v => `${v.toLocaleString(Qt.locale(), "f", 1)}×`
    }

    SettingGroup {
        section: "mouse"
        title: Translation.tr("Mouse")
        SettingSlider {
            icon: "mouse"
            title: Translation.tr("Pointer speed")
            from: -1
            to: 1
            stepSize: 0.05
            value: root.info.speed ?? 0
            format: v => `${v > 0 ? "+" : ""}${Math.round(v * 100)}`
            onPicked: v => root.set("speed", v.toFixed(2))
        }
        SettingSwitch {
            icon: "trending_up"
            title: Translation.tr("Acceleration")
            subtitle: Translation.tr("The faster you move the mouse, the farther the pointer goes")
            checked: root.info.acceleration !== "flat"
            onChanged: on => root.set("acceleration", on ? "adaptive" : "flat")
        }
        Scroll {
            value: root.info.scroll ?? 1
            onPicked: v => root.set("scroll", v.toFixed(2))
        }
        SettingSwitch {
            icon: "swipe_vertical"
            title: Translation.tr("Natural scrolling")
            subtitle: Translation.tr("The page follows the wheel, as on a phone")
            checked: root.info.natural ?? false
            onChanged: on => root.set("natural", on ? "on" : "off")
        }
        SettingSwitch {
            icon: "back_hand"
            title: Translation.tr("Left-handed")
            subtitle: Translation.tr("Swaps the left and right buttons")
            checked: root.info.leftHanded ?? false
            onChanged: on => root.set("leftHanded", on ? "on" : "off")
        }
        SettingSwitch {
            icon: "select_window"
            title: Translation.tr("The window under the pointer gets the keyboard")
            subtitle: Translation.tr("Without needing to click")
            checked: (root.info.focusFollows ?? "1") === "1"
            onChanged: on => root.set("focusFollows", on ? "1" : "2")
        }
    }

    SettingGroup {
        section: "touchpad"
        visible: root.info.touchpad ?? false
        title: Translation.tr("Touchpad")
        SettingSwitch {
            icon: "touch_app"
            title: Translation.tr("Tap to click")
            checked: root.info.padTap ?? false
            onChanged: on => root.set("padTap", on ? "on" : "off")
        }
        SettingSwitch {
            icon: "swipe_vertical"
            title: Translation.tr("Natural scrolling")
            checked: root.info.padNatural ?? false
            onChanged: on => root.set("padNatural", on ? "on" : "off")
        }
        SettingSwitch {
            icon: "do_not_touch"
            title: Translation.tr("Turn it off while typing")
            checked: root.info.padTyping ?? false
            onChanged: on => root.set("padTyping", on ? "on" : "off")
        }
        SettingSwitch {
            icon: "fingerprint"
            title: Translation.tr("Right click with two fingers")
            subtitle: Translation.tr("If it is off, the right click is in the lower right corner")
            checked: root.info.padFingers ?? false
            onChanged: on => root.set("padFingers", on ? "on" : "off")
        }
        Scroll {
            value: root.info.padScroll ?? 1
            onPicked: v => root.set("padScroll", v.toFixed(2))
        }
    }

    SettingPicker {
        id: picker
        title: Translation.tr("Add a layout")
        searchHint: Translation.tr("Language or country")
        items: root.known.filter(k => !root.mine.split(",").includes(root.key(k))).map(k => ({ name: k.name, detail: root.key(k), value: root.key(k) }))
        onPicked: value => root.setLayouts([...root.mine.split(","), value])
    }
}
