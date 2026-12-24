import QtQuick
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Desktop")

    readonly property var clock: Config.options.background.widgets.clock
    function inUse(style: string): bool {
        return root.clock.enable && (root.clock.styleLocked === style || !root.clock.showOnlyWhenLocked && root.clock.style === style);
    }
    readonly property bool dialShown: root.inUse("cookie")
    readonly property bool digitsShown: root.inUse("digital")
    readonly property var clockStyles: [
        { value: "cookie", name: Translation.tr("With hands") },
        { value: "digital", name: Translation.tr("Digital") }
    ]
    readonly property var places: [
        { value: "free", name: Translation.tr("Where you drag it") },
        { value: "leastBusy", name: Translation.tr("Least busy") },
        { value: "mostBusy", name: Translation.tr("Most busy") }
    ]

    FontPicker { id: fonts }

    SettingGroup {
        section: "clock"
        leadsTo: ["dial", "digits"]
        title: Translation.tr("Clock")
        SettingSwitch {
            icon: "schedule"
            title: Translation.tr("Show a clock on the desktop")
            checked: root.clock.enable
            onChanged: on => root.clock.enable = on
        }
        SettingSwitch {
            enabled: root.clock.enable
            icon: "lock_clock"
            title: Translation.tr("Show only when locked")
            checked: root.clock.showOnlyWhenLocked
            onChanged: on => root.clock.showOnlyWhenLocked = on
        }
        SettingChoice {
            enabled: root.clock.enable
            icon: "open_with"
            title: Translation.tr("Place of the clock")
            value: root.clock.placementStrategy
            options: root.places
            onPicked: value => root.clock.placementStrategy = value
        }
        SettingChoice {
            enabled: root.clock.enable && !root.clock.showOnlyWhenLocked
            icon: "style"
            title: Translation.tr("Clock style")
            value: root.clock.style
            options: root.clockStyles
            onPicked: value => root.clock.style = value
        }
        SettingChoice {
            enabled: root.clock.enable
            icon: "screen_lock_landscape"
            title: Translation.tr("Clock style on the lock screen")
            value: root.clock.styleLocked
            options: root.clockStyles
            onPicked: value => root.clock.styleLocked = value
        }
    }

    SettingGroup {
        id: dial
        readonly property var cookie: root.clock.cookie
        section: "dial"
        visible: root.dialShown
        title: Translation.tr("Clock with hands")
        SettingChoice {
            icon: "history_toggle_off"
            title: Translation.tr("Dial")
            value: dial.cookie.dialNumberStyle
            options: [
                { value: "none", name: Translation.tr("Empty") },
                { value: "dots", name: Translation.tr("Dots") },
                { value: "full", name: Translation.tr("Lines") },
                { value: "numbers", name: Translation.tr("Numbers") }
            ]
            onPicked: value => {
                dial.cookie.dialNumberStyle = value;
                // They would be one on top of the other
                if (!["dots", "full"].includes(value)) dial.cookie.hourMarks = false;
                if (value === "numbers") dial.cookie.timeIndicators = false;
            }
        }
        SettingChoice {
            icon: "hourglass_bottom"
            title: Translation.tr("Hour hand")
            value: dial.cookie.hourHandStyle
            options: [
                { value: "hide", name: Translation.tr("Not shown") },
                { value: "classic", name: Translation.tr("Classic") },
                { value: "hollow", name: Translation.tr("Hollow") },
                { value: "fill", name: Translation.tr("Fill") }
            ]
            onPicked: value => dial.cookie.hourHandStyle = value
        }
        SettingChoice {
            icon: "schedule"
            title: Translation.tr("Minute hand")
            value: dial.cookie.minuteHandStyle
            options: [
                { value: "hide", name: Translation.tr("Not shown") },
                { value: "classic", name: Translation.tr("Classic") },
                { value: "thin", name: Translation.tr("Thin") },
                { value: "medium", name: Translation.tr("Medium") },
                { value: "bold", name: Translation.tr("Bold") }
            ]
            onPicked: value => dial.cookie.minuteHandStyle = value
        }
        SettingSwitch {
            icon: "timer"
            title: Translation.tr("Show the seconds")
            subtitle: Translation.tr("The clock is drawn again every second, which uses a little more battery")
            checked: Config.options.time.secondPrecision
            onChanged: on => Config.options.time.secondPrecision = on
        }
        SettingChoice {
            enabled: Config.options.time.secondPrecision
            icon: "pace"
            title: Translation.tr("Second hand")
            value: dial.cookie.secondHandStyle
            options: [
                { value: "hide", name: Translation.tr("Not shown") },
                { value: "classic", name: Translation.tr("Classic") },
                { value: "line", name: Translation.tr("Line") },
                { value: "dot", name: Translation.tr("Dot") }
            ]
            onPicked: value => dial.cookie.secondHandStyle = value
        }
        SettingChoice {
            icon: "event"
            title: Translation.tr("Date")
            value: dial.cookie.dateStyle
            options: [
                { value: "hide", name: Translation.tr("Not shown") },
                { value: "bubble", name: Translation.tr("Bubble") },
                { value: "border", name: Translation.tr("Around the edge") },
                { value: "rect", name: Translation.tr("Rect") }
            ]
            onPicked: value => dial.cookie.dateStyle = value
        }
        SettingSwitch {
            enabled: ["dots", "full"].includes(dial.cookie.dialNumberStyle)
            icon: "brightness_7"
            title: Translation.tr("Hour marks")
            subtitle: enabled ? "" : Translation.tr("Only with the dots or the lines in the dial")
            checked: dial.cookie.hourMarks
            onChanged: on => dial.cookie.hourMarks = on
        }
        SettingSwitch {
            enabled: dial.cookie.dialNumberStyle !== "numbers"
            icon: "timer_10"
            title: Translation.tr("Digits in the middle")
            subtitle: enabled ? "" : Translation.tr("Not with the numbers in the dial")
            checked: dial.cookie.timeIndicators
            onChanged: on => dial.cookie.timeIndicators = on
        }
        SettingSlider {
            icon: "cookie"
            title: Translation.tr("Waves of the edge")
            from: 0
            to: 40
            stepSize: 1
            format: v => `${Math.round(v)}`
            value: dial.cookie.sides
            onPicked: v => dial.cookie.sides = Math.round(v)
        }
    }

    SettingGroup {
        id: digits
        readonly property var digital: root.clock.digital
        section: "digits"
        visible: root.digitsShown
        title: Translation.tr("Digital clock")
        SettingSwitch {
            icon: "date_range"
            title: Translation.tr("Show date")
            checked: digits.digital.showDate
            onChanged: on => digits.digital.showDate = on
        }
        SettingSwitch {
            icon: "vertical_distribute"
            title: Translation.tr("Hours above the minutes")
            checked: digits.digital.vertical
            onChanged: on => digits.digital.vertical = on
        }
        SettingSwitch {
            icon: "animation"
            title: Translation.tr("Animate time change")
            checked: digits.digital.animateChange
            onChanged: on => digits.digital.animateChange = on
        }
        SettingSwitch {
            icon: "format_align_left"
            title: Translation.tr("Use adaptive alignment")
            subtitle: Translation.tr("To the left, the center or the right, depending on where the clock is")
            checked: digits.digital.adaptiveAlignment
            onChanged: on => digits.digital.adaptiveAlignment = on
        }
        SettingRow {
            icon: "text_format"
            title: Translation.tr("Font of the clock")
            subtitle: digits.digital.font.family
            clickable: true
            onClicked: fonts.pick(title, digits.digital.font.family, family => digits.digital.font.family = family)
        }
        SettingSlider {
            icon: "format_size"
            title: Translation.tr("Size of the digits")
            from: 50
            to: 700
            stepSize: 10
            format: v => `${Math.round(v)}`
            value: digits.digital.font.size
            onPicked: v => digits.digital.font.size = Math.round(v)
        }
        SettingSlider {
            icon: "format_bold"
            title: Translation.tr("Thickness")
            from: 1
            to: 1000
            stepSize: 10
            format: v => `${Math.round(v)}`
            value: digits.digital.font.weight
            onPicked: v => digits.digital.font.weight = Math.round(v)
        }
        SettingSlider {
            icon: "fit_width"
            title: Translation.tr("Width")
            subtitle: Translation.tr("Only in some fonts, such as Google Sans Flex")
            from: 25
            to: 125
            stepSize: 1
            format: v => `${Math.round(v)} %`
            value: digits.digital.font.width
            onPicked: v => digits.digital.font.width = Math.round(v)
        }
        SettingSlider {
            icon: "line_curve"
            title: Translation.tr("Roundness")
            subtitle: Translation.tr("Only in some fonts, such as Google Sans Flex")
            from: 0
            to: 100
            stepSize: 5
            format: v => `${Math.round(v)} %`
            value: digits.digital.font.roundness
            onPicked: v => digits.digital.font.roundness = Math.round(v)
        }
    }

    SettingGroup {
        section: "quote"
        title: Translation.tr("Quote")
        SettingSwitch {
            enabled: root.clock.enable
            icon: "format_quote"
            title: Translation.tr("Show a quote below the clock")
            checked: root.clock.quote.enable
            onChanged: on => root.clock.quote.enable = on
        }
        SettingText {
            enabled: root.clock.enable && root.clock.quote.enable
            wide: true
            icon: "edit"
            title: Translation.tr("Text of the quote")
            value: root.clock.quote.text
            onEdited: text => root.clock.quote.text = text
        }
    }

    SettingGroup {
        section: "weather"
        title: Translation.tr("Weather")
        SettingSwitch {
            icon: "partly_cloudy_day"
            title: Translation.tr("Show the weather on the desktop")
            subtitle: Translation.tr("The city and the degrees are chosen in Services")
            checked: Config.options.background.widgets.weather.enable
            onChanged: on => Config.options.background.widgets.weather.enable = on
        }
        SettingChoice {
            enabled: Config.options.background.widgets.weather.enable
            icon: "open_with"
            title: Translation.tr("Place of the weather")
            value: Config.options.background.widgets.weather.placementStrategy
            options: root.places
            onPicked: value => Config.options.background.widgets.weather.placementStrategy = value
        }
    }

    SettingGroup {
        id: motion
        readonly property var parallax: Config.options.background.parallax
        section: "motion"
        title: Translation.tr("Motion of the wallpaper")
        SettingSwitch {
            icon: "workspaces"
            title: Translation.tr("It moves when changing workspace")
            checked: motion.parallax.enableWorkspace
            onChanged: on => motion.parallax.enableWorkspace = on
        }
        SettingSwitch {
            icon: "side_navigation"
            title: Translation.tr("It moves when opening a side panel")
            checked: motion.parallax.enableSidebar
            onChanged: on => motion.parallax.enableSidebar = on
        }
        SettingSwitch {
            enabled: motion.parallax.enableWorkspace
            icon: "swap_vert"
            title: Translation.tr("Up and down")
            subtitle: Translation.tr("Instead of from side to side")
            checked: motion.parallax.vertical
            onChanged: on => motion.parallax.vertical = on
        }
        SettingSlider {
            icon: "loupe"
            title: Translation.tr("Wallpaper zoom")
            subtitle: Translation.tr("What is left over is the room it has to move")
            from: 0.1
            to: 2
            stepSize: 0.01
            value: motion.parallax.workspaceZoom
            onPicked: v => motion.parallax.workspaceZoom = Math.round(v * 100) / 100
        }
    }
}
