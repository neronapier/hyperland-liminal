import QtQuick
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Bar")
    readonly property var bar: Config.options.bar

    SettingGroup {
        section: "position"
        SettingChoice {
            icon: "dock_to_bottom"
            title: Translation.tr("Bar position")
            value: (root.bar.bottom ? 1 : 0) | (root.bar.vertical ? 2 : 0)
            options: [
                { value: 0, name: Translation.tr("Top") },
                { value: 1, name: Translation.tr("Bottom") },
                { value: 2, name: Translation.tr("Left") },
                { value: 3, name: Translation.tr("Right") }
            ]
            onPicked: value => {
                root.bar.bottom = (value & 1) !== 0;
                root.bar.vertical = (value & 2) !== 0;
            }
        }
        SettingSwitch {
            icon: "shelf_auto_hide"
            title: Translation.tr("Automatically hide")
            subtitle: Translation.tr("It comes out when the pointer reaches the edge")
            checked: root.bar.autoHide.enable
            onChanged: on => root.bar.autoHide.enable = on
        }
        SettingChoice {
            icon: "line_curve"
            title: Translation.tr("Shape of the bar")
            value: root.bar.cornerStyle
            options: [
                { value: 0, name: Translation.tr("Hug") },
                { value: 1, name: Translation.tr("Float") },
                { value: 2, name: Translation.tr("Straight") }
            ]
            onPicked: value => root.bar.cornerStyle = value
        }
        SettingChoice {
            icon: "location_chip"
            title: Translation.tr("How its parts are told apart")
            value: root.bar.borderless
            options: [
                { value: false, name: Translation.tr("With a background") },
                { value: true, name: Translation.tr("With lines") }
            ]
            onPicked: value => root.bar.borderless = value
        }
    }

    SettingGroup {
        section: "content"
        title: Translation.tr("What it shows")
        SettingSwitch {
            icon: "partly_cloudy_day"
            title: Translation.tr("Weather")
            subtitle: Translation.tr("The city and the degrees are chosen in Services")
            checked: root.bar.weather.enable
            onChanged: on => root.bar.weather.enable = on
        }
        SettingSwitch {
            icon: "notifications_unread"
            title: Translation.tr("How many notifications are unread")
            subtitle: Translation.tr("Off, there is only a dot")
            checked: root.bar.indicators.notifications.showUnreadCount
            onChanged: on => root.bar.indicators.notifications.showUnreadCount = on
        }
        SettingSwitch {
            icon: "ads_click"
            title: Translation.tr("Details only with a click")
            subtitle: Translation.tr("Off, resting the pointer on the clock, the battery or the weather is enough")
            checked: root.bar.tooltips.clickToShow
            onChanged: on => root.bar.tooltips.clickToShow = on
        }
    }

    SettingGroup {
        id: buttons
        readonly property var shown: root.bar.utilButtons
        section: "buttons"
        title: Translation.tr("Buttons")
        SettingSwitch {
            icon: "screenshot_region"
            title: Translation.tr("Screen snip")
            checked: buttons.shown.showScreenSnip
            onChanged: on => buttons.shown.showScreenSnip = on
        }
        SettingSwitch {
            icon: "videocam"
            title: Translation.tr("Record the screen")
            checked: buttons.shown.showScreenRecord
            onChanged: on => buttons.shown.showScreenRecord = on
        }
        SettingSwitch {
            icon: "colorize"
            title: Translation.tr("Color picker")
            checked: buttons.shown.showColorPicker
            onChanged: on => buttons.shown.showColorPicker = on
        }
        SettingSwitch {
            icon: "keyboard"
            title: Translation.tr("Keyboard toggle")
            checked: buttons.shown.showKeyboardToggle
            onChanged: on => buttons.shown.showKeyboardToggle = on
        }
        SettingSwitch {
            icon: "mic"
            title: Translation.tr("Mic toggle")
            checked: buttons.shown.showMicToggle
            onChanged: on => buttons.shown.showMicToggle = on
        }
        SettingSwitch {
            icon: "dark_mode"
            title: Translation.tr("Dark/Light toggle")
            checked: buttons.shown.showDarkModeToggle
            onChanged: on => buttons.shown.showDarkModeToggle = on
        }
        SettingSwitch {
            icon: "speed"
            title: Translation.tr("Power mode")
            checked: buttons.shown.showPerformanceProfileToggle
            onChanged: on => buttons.shown.showPerformanceProfileToggle = on
        }
        SettingSwitch {
            icon: "mop"
            title: Translation.tr("Free the graphics card")
            subtitle: Translation.tr("Only NVIDIA. It closes the artificial intelligence programs that are using it, such as Ollama or ComfyUI.")
            checked: buttons.shown.showGpuClean
            onChanged: on => buttons.shown.showGpuClean = on
        }
    }

    SettingGroup {
        section: "tray"
        title: Translation.tr("Icons of the applications")
        SettingSwitch {
            icon: "keep"
            title: Translation.tr("Always in sight")
            subtitle: Translation.tr("Off, they are kept behind an arrow, except the ones you pin")
            checked: Config.options.tray.invertPinnedItems
            onChanged: on => Config.options.tray.invertPinnedItems = on
        }
        SettingSwitch {
            icon: "colors"
            title: Translation.tr("In the colors of the wallpaper")
            checked: Config.options.tray.monochromeIcons
            onChanged: on => Config.options.tray.monochromeIcons = on
        }
    }

    SettingGroup {
        id: spaces
        readonly property var workspaces: root.bar.workspaces
        section: "workspaces"
        title: Translation.tr("Workspaces")
        SettingSlider {
            icon: "view_column"
            title: Translation.tr("Workspaces shown")
            from: 1
            to: 30
            stepSize: 1
            format: v => `${Math.round(v)}`
            value: spaces.workspaces.shown
            onPicked: v => spaces.workspaces.shown = Math.round(v)
        }
        SettingSwitch {
            icon: "apps"
            title: Translation.tr("Icon of the application that is in each one")
            checked: spaces.workspaces.showAppIcons
            onChanged: on => spaces.workspaces.showAppIcons = on
        }
        SettingSwitch {
            enabled: spaces.workspaces.showAppIcons
            icon: "colors"
            title: Translation.tr("Icons in the colors of the wallpaper")
            checked: spaces.workspaces.monochromeIcons
            onChanged: on => spaces.workspaces.monochromeIcons = on
        }
        SettingSwitch {
            icon: "counter_1"
            title: Translation.tr("Always show numbers")
            subtitle: Translation.tr("Off, they appear while holding Super")
            checked: spaces.workspaces.alwaysShowNumbers
            onChanged: on => spaces.workspaces.alwaysShowNumbers = on
        }
        SettingSlider {
            enabled: !spaces.workspaces.alwaysShowNumbers
            icon: "touch_long"
            title: Translation.tr("How long Super is held to see them")
            from: 0
            to: 1000
            stepSize: 50
            format: v => `${Math.round(v)} ms`
            value: spaces.workspaces.showNumberDelay
            onPicked: v => spaces.workspaces.showNumberDelay = Math.round(v)
        }
        SettingChoice {
            icon: "123"
            title: Translation.tr("Number style")
            // The initial value, 1 and 2, is also the usual numbers
            value: JSON.stringify(spaces.workspaces.numberMap.filter((n, i) => n !== `${i + 1}`))
            options: [
                { value: "[]", name: "1, 2, 3" },
                { value: '["I","II","III","IV","V","VI","VII","VIII","IX","X","XI","XII","XIII","XIV","XV","XVI","XVII","XVIII","XIX","XX"]', name: "I, II, III" },
                { value: '["一","二","三","四","五","六","七","八","九","十","十一","十二","十三","十四","十五","十六","十七","十八","十九","二十"]', name: "一, 二, 三" }
            ]
            onPicked: value => spaces.workspaces.numberMap = JSON.parse(value)
        }
    }
}
