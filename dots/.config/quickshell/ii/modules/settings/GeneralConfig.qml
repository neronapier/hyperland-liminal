import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

SettingPage {
    id: root
    title: Translation.tr("General")

    SettingGroup {
        id: ear
        readonly property var protection: Config.options.audio.protection
        section: "volume"
        title: Translation.tr("Volume")
        SettingSwitch {
            icon: "hearing"
            title: Translation.tr("Protect the ears")
            subtitle: Translation.tr("The volume does not jump suddenly or go above a limit")
            checked: ear.protection.enable
            onChanged: on => ear.protection.enable = on
        }
        SettingSlider {
            enabled: ear.protection.enable
            icon: "arrow_warm_up"
            title: Translation.tr("How much it can go up at once")
            from: 0
            to: 100
            stepSize: 1
            format: v => `${Math.round(v)} %`
            value: ear.protection.maxAllowedIncrease
            onPicked: v => ear.protection.maxAllowedIncrease = Math.round(v)
        }
        SettingSlider {
            enabled: ear.protection.enable
            icon: "vertical_align_top"
            title: Translation.tr("Volume limit")
            from: 0
            to: 154 // The mixer of the system goes up to 153 %
            stepSize: 1
            format: v => `${Math.round(v)} %`
            value: ear.protection.maxAllowed
            onPicked: v => ear.protection.maxAllowed = Math.round(v)
        }
    }

    SettingGroup {
        section: "sounds"
        title: Translation.tr("Alert sounds")
        SettingSwitch {
            icon: "battery_android_full"
            title: Translation.tr("Battery alerts")
            subtitle: Translation.tr("When it is low, when it is full and when the charger is connected")
            checked: Config.options.sounds.battery
            onChanged: on => Config.options.sounds.battery = on
        }
        SettingSwitch {
            icon: "av_timer"
            title: Translation.tr("Pomodoro")
            subtitle: Translation.tr("When a work or rest period ends")
            checked: Config.options.sounds.pomodoro
            onChanged: on => Config.options.sounds.pomodoro = on
        }
    }

    SettingGroup {
        id: battery
        readonly property var options: Config.options.battery
        readonly property var percent: v => `${Math.round(v)} %`
        section: "battery"
        title: Translation.tr("Battery")
        StyledText {
            visible: !Battery.available
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("This computer has no battery")
            color: Appearance.colors.colOnSurfaceVariant
        }
        SettingSlider {
            visible: Battery.available
            icon: "battery_android_2"
            title: Translation.tr("Tell when it is low")
            from: 0
            to: 100
            stepSize: 5
            format: battery.percent
            value: battery.options.low
            onPicked: v => battery.options.low = Math.round(v)
        }
        SettingSlider {
            visible: Battery.available
            icon: "battery_android_alert"
            title: Translation.tr("Insist when it is almost empty")
            from: 0
            to: 100
            stepSize: 1
            format: battery.percent
            value: battery.options.critical
            onPicked: v => battery.options.critical = Math.round(v)
        }
        SettingSwitch {
            visible: Battery.available
            icon: "bedtime"
            title: Translation.tr("Suspend before it runs out")
            checked: battery.options.automaticSuspend
            onChanged: on => battery.options.automaticSuspend = on
        }
        SettingSlider {
            visible: Battery.available
            enabled: battery.options.automaticSuspend
            icon: "pause"
            title: Translation.tr("Suspend with")
            from: 0
            to: 100
            stepSize: 1
            format: battery.percent
            value: battery.options.suspend
            onPicked: v => battery.options.suspend = Math.round(v)
        }
        SettingChoice {
            visible: Battery.available
            icon: "battery_android_full"
            title: Translation.tr("Tell when it is charged")
            subtitle: Translation.tr("To unplug it in time")
            readonly property var usual: [60, 65, 70, 75, 80, 85, 90, 95, 100]
            value: Math.min(battery.options.full, 101)
            options: [
                { value: 101, name: Translation.tr("Never") },
                ...(value > 100 || usual.includes(value) ? usual : [...usual, value].sort((a, b) => a - b)).map(v => ({ value: v, name: battery.percent(v) }))
            ]
            onPicked: value => battery.options.full = value
        }
    }

    SettingGroup {
        section: "content"
        title: Translation.tr("Anime and adult content")
        SettingChoice {
            icon: "bookmark_heart"
            title: Translation.tr("Anime images")
            subtitle: Translation.tr("A tab of the left panel to look for illustrations and wallpapers")
            choiceWidth: 260
            value: Config.options.policies.weeb
            options: [
                { value: 0, name: Translation.tr("Off") },
                { value: 1, name: Translation.tr("On") },
                { value: 2, name: Translation.tr("On, without naming it") }
            ]
            onPicked: value => Config.options.policies.weeb = value
        }
        SettingSwitch {
            icon: "wallpaper"
            title: Translation.tr("Hide the wallpaper in public places")
            subtitle: Translation.tr("On the network of a café, a school or a company, if its name suggests anime or adult content")
            checked: Config.options.workSafety.enable.wallpaper
            onChanged: on => Config.options.workSafety.enable.wallpaper = on
        }
        SettingSwitch {
            icon: "assignment"
            title: Translation.tr("Hide copied images in public places")
            subtitle: Translation.tr("On those same networks, the ones in the clipboard that come from adult websites")
            checked: Config.options.workSafety.enable.clipboard
            onChanged: on => Config.options.workSafety.enable.clipboard = on
        }
    }
}
