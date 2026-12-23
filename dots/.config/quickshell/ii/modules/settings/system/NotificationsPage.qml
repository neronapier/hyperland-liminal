import QtQuick
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Notifications")
    SettingGroup {
        section: "general"
        SettingSwitch {
            icon: "notifications_paused"
            title: Translation.tr("Do not disturb")
            subtitle: Translation.tr("They are kept in the panel without appearing on the screen. Alarms still ring.")
            checked: Config.options.notifications.silent
            onChanged: on => Config.options.notifications.silent = on
        }
        SettingSlider {
            icon: "timer"
            title: Translation.tr("Time on the screen")
            from: 2
            to: 20
            stepSize: 1
            value: Config.options.notifications.timeout / 1000
            format: v => `${Math.round(v)} s`
            onPicked: v => Config.options.notifications.timeout = Math.round(v) * 1000
        }
        SettingChoice {
            visible: Quickshell.screens.length > 1 || Config.options.notifications.forceMonitor.enable
            icon: "monitor"
            title: Translation.tr("Screen where they appear")
            value: Config.options.notifications.forceMonitor.enable ? Config.options.notifications.forceMonitor.name : ""
            options: [{ value: "", name: Translation.tr("The one in use") }, ...Quickshell.screens.map(s => ({ value: s.name, name: s.model && s.model !== s.name ? `${s.model} (${s.name})` : s.name }))]
            onPicked: value => {
                Config.options.notifications.forceMonitor.name = value;
                Config.options.notifications.forceMonitor.enable = value.length > 0;
            }
        }
        SettingRow {
            icon: "notifications_active"
            title: Translation.tr("See how they look")
            SettingButton {
                buttonText: Translation.tr("Send a test")
                onClicked: Quickshell.execDetached(["notify-send", "-a", Translation.tr("Settings"), "-i", "preferences-desktop-notification", Translation.tr("Test notification"), Translation.tr("This is how notifications will arrive")])
            }
        }
    }
}
