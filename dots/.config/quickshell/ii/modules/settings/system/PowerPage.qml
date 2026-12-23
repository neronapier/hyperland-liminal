pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell.Services.UPower
import qs.modules.common
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Power")
    loading: !status.loaded && status.error.length === 0
    errorSource: change
    error: status.error
    onErrorClosed: change.error = status.error = ""
    readonly property var info: status.result ?? ({ idle: {}, lid: null })
    readonly property UPowerDevice battery: UPower.displayDevice

    SystemCommand {
        id: status
        Component.onCompleted: ask(["liminal", "system", "power"])
    }
    SystemCommand {
        id: change
        onDone: status.ask(["liminal", "system", "power"])
        onFailed: status.ask(["liminal", "system", "power"])
    }

    function lengthText(seconds: real): string {
        const m = Math.round(seconds / 60);
        return m >= 60 ? `${Math.floor(m / 60)} h${m % 60 ? ` ${m % 60} min` : ""}` : `${m} min`;
    }
    component Wait: SettingChoice {
        id: wait
        property string what
        readonly property int seconds: root.info.idle[wait.what] ?? 0
        value: wait.seconds
        choiceWidth: 190
        options: {
            const usual = [60, 120, 180, 300, 600, 900, 1200, 1800, 2700, 3600, 7200, 10800];
            const all = wait.seconds > 0 && !usual.includes(wait.seconds) ? [...usual, wait.seconds].sort((a, b) => a - b) : usual;
            return [...all.map(s => ({ value: s, name: root.lengthText(s) })), { value: 0, name: Translation.tr("Never") }];
        }
    }

    SettingGroup {
        visible: root.battery?.isLaptopBattery ?? false
        title: Translation.tr("Battery")
        SettingRow {
            readonly property bool charging: root.battery.state === UPowerDeviceState.Charging
            icon: charging ? "battery_charging_full" : "battery_full"
            title: `${Math.round(root.battery.percentage * 100)} %`
            subtitle: root.battery.state === UPowerDeviceState.FullyCharged ? Translation.tr("Charged")
                : charging && root.battery.timeToFull > 0 ? Translation.tr("Charging: %1 left").arg(root.lengthText(root.battery.timeToFull))
                : charging ? Translation.tr("Charging")
                : root.battery.timeToEmpty > 0 ? Translation.tr("%1 of use left").arg(root.lengthText(root.battery.timeToEmpty)) : ""
            StyledProgressBar {
                valueBarWidth: 230
                valueBarHeight: 8
                value: root.battery.percentage
            }
        }
        SettingRow {
            visible: root.battery.healthSupported
            icon: "ecg_heart"
            title: Translation.tr("Health")
            subtitle: Translation.tr("It keeps %1 % of its original capacity").arg(Math.round(root.battery.healthPercentage))
        }
    }

    SettingGroup {
        section: "mode"
        title: Translation.tr("Power mode")
        component Mode: SettingRadio {
            property int profile
            active: PowerProfiles.profile === profile
            onChosen: PowerProfiles.profile = profile
        }
        Mode {
            profile: PowerProfile.PowerSaver
            title: Translation.tr("Power saver")
            subtitle: Translation.tr("The battery lasts longer and there is less noise")
        }
        Mode {
            profile: PowerProfile.Balanced
            title: Translation.tr("Balanced")
            subtitle: Translation.tr("Fast when needed. The recommended one")
        }
        Mode {
            visible: PowerProfiles.hasPerformanceProfile
            profile: PowerProfile.Performance
            title: Translation.tr("Performance")
            subtitle: Translation.tr("The maximum speed, with more use of energy")
        }
        SettingNotice {
            Layout.margins: 8
            visible: PowerProfiles.degradationReason !== PerformanceDegradationReason.None
            text: PowerProfiles.degradationReason === PerformanceDegradationReason.LapDetected ? Translation.tr("The computer goes slower because it is on your lap") : Translation.tr("The computer goes slower because it is hot")
        }
    }

    SettingGroup {
        section: "idle"
        title: Translation.tr("When the computer is not used")
        Wait {
            what: "lock"
            icon: "lock"
            title: Translation.tr("Lock the session")
            onPicked: value => change.ask(["liminal", "system", "power", "idle", "--lock", String(value)])
        }
        Wait {
            what: "screen"
            icon: "desktop_access_disabled"
            title: Translation.tr("Turn off the screen")
            onPicked: value => change.ask(["liminal", "system", "power", "idle", "--screen", String(value)])
        }
        Wait {
            what: "sleep"
            icon: "bedtime"
            title: Translation.tr("Suspend")
            onPicked: value => change.ask(["liminal", "system", "power", "idle", "--sleep", String(value)])
        }
    }

    SettingGroup {
        section: "lid"
        visible: root.info.lid !== null
        title: Translation.tr("Lid")
        SettingChoice {
            icon: "laptop_chromebook"
            title: Translation.tr("When closing the lid")
            value: root.info.lid ?? "suspend"
            options: [
                { value: "suspend", name: Translation.tr("Suspend") },
                { value: "lock", name: Translation.tr("Lock the session") },
                { value: "ignore", name: Translation.tr("Do nothing") }
            ]
            onPicked: value => change.ask(["liminal", "system", "power", "lid", value])
        }
    }
}
