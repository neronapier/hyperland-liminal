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
    error: status.error || root.hibernationError
    onErrorClosed: change.error = status.error = root.hibernationError = ""
    property string hibernationError
    readonly property var info: status.result ?? ({ idle: {}, lid: null })
    readonly property UPowerDevice battery: UPower.displayDevice

    SystemCommand {
        id: status
        Component.onCompleted: ask(["liminal", "system", "power"])
    }
    SystemCommand {
        id: change
        onDone: status.ask(["liminal", "system", "power"])
        onFailed: error => {
            // Those that are only a word have their text here.
            const known = { busy: Translation.tr("Another change is being made. Wait a moment."), memory: Translation.tr("What is open does not fit without that space. Close some program and try again.") };
            const word = error.toLowerCase();
            root.hibernationError = known[word] ?? (["space", "copy", "kernel", "firmware", "filesystem"].includes(word) ? root.hibernationText(Object.assign({}, root.hibernation, { why: word })) : "");
            if (root.hibernationError.length > 0) change.error = "";
            status.ask(["liminal", "system", "power"]);
        }
    }

    readonly property var hibernation: root.info.hibernation ?? null
    /** Why it can't be turned on, or why it can't be used right now. */
    function hibernationText(h: var): string {
        switch (h.why) {
        case "kernel": return Translation.tr("The kernel of this computer does not allow it");
        case "firmware": return Translation.tr("It needs a computer that starts with UEFI");
        case "filesystem": return Translation.tr("The disk of the system uses a format in which the memory can't be saved");
        case "copy": return Translation.tr("You have gone back to a copy of the system: restart first");
        case "restart": return Translation.tr("The system has been updated: restart before hibernating");
        case "other": return Translation.tr("You have started with another kernel. To hibernate, restart with the usual one.");
        case "pending": return Translation.tr("Restart the computer to finish turning it on");
        case "space": return Translation.tr("It needs %1 of the disk, with some space to spare, and there is %2 free").arg(root.size(h.size)).arg(root.size(h.free));
        case "memory": return Translation.tr("There is too much open for now. Close some program to hibernate.");
        }
        return h.on ? Translation.tr("The memory is saved in %1 of the disk. It is in the session menu.").arg(root.size(h.size))
            : Translation.tr("Saves what is open to the disk and turns off the computer. When you come back, everything is as it was.");
    }
    function size(bytes: real): string {
        return `${(bytes / 1e9).toLocaleString(Qt.locale(), "f", bytes < 1e11 ? 1 : 0)} GB`;
    }

    function lengthText(seconds: real): string {
        if (seconds < 60) return `${Math.round(seconds)} s`;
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
        section: "limit"
        visible: !!root.info.limit
        title: Translation.tr("Care of the battery")
        SettingSwitch {
            icon: "battery_profile"
            title: Translation.tr("Limit the charge")
            subtitle: root.info.limit?.end ? Translation.tr("It stops charging at %1 %, so that the battery lasts more years. Best if it is almost always plugged in.").arg(root.info.limit.end)
                : Translation.tr("It stops charging before it is full, so that the battery lasts more years. Best if it is almost always plugged in.")
            checked: root.info.limit?.on ?? false
            busy: change.busy
            onChanged: on => change.ask(["liminal", "system", "power", "limit", on ? "on" : "off"])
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

    SettingGroup {
        section: "hibernation"
        visible: root.hibernation !== null
        title: Translation.tr("Hibernation")
        SettingSwitch {
            icon: "downloading"
            title: Translation.tr("Allow hibernating")
            subtitle: root.hibernation ? root.hibernationText(root.hibernation) : ""
            checked: root.hibernation?.on ?? false
            // Without space or a system that allows it, it can still be turned off.
            enabled: checked || (root.hibernation?.why ?? "") === ""
            busy: change.busy
            onChanged: on => {
                if (on) turnOn.open();
                else change.ask(["liminal", "system", "power", "hibernation", "off"]);
            }
        }
        SettingChoice {
            readonly property int after: root.hibernation?.after ?? 0
            visible: root.hibernation?.on ?? false
            icon: "timer"
            choiceWidth: 190
            title: Translation.tr("Hibernate after suspending")
            subtitle: Translation.tr("Also when closing the lid. After that time, or before if the battery runs low, everything is saved and the computer turns off.")
            // What is no longer safe can still be turned off.
            enabled: after > 0 || root.hibernation?.why === ""
            value: after
            options: [...new Set([0, 30, 60, 120, 180, 360, after])].sort((a, b) => a - b).map(m => ({ value: m, name: m === 0 ? Translation.tr("Never") : root.lengthText(m * 60) }))
            onPicked: value => change.ask(["liminal", "system", "power", "hibernate-after", value === 0 ? "never" : `${value}`])
        }
        SettingNotice {
            Layout.margins: 8
            icon: "lock_open"
            text: root.hibernation?.on && !root.hibernation.encrypted ? Translation.tr("The disk is not encrypted: when hibernating, whoever takes it can read what was open, passwords included.") : ""
        }
    }

    SettingDialog {
        id: turnOn
        // The dialog hides for good what has no height when it is created, so the notice starts by being there.
        readonly property var info: root.hibernation ?? ({ size: 0, free: 0, encrypted: false })
        title: Translation.tr("Allow hibernating?")
        description: Translation.tr("%1 of the disk are set aside, as much as the memory of the computer. There will be %2 left free. Turning it off gives the space back.").arg(root.size(info.size)).arg(root.size(info.free - info.size))
        acceptText: Translation.tr("Allow")
        onAccepted: {
            turnOn.close();
            change.ask(["liminal", "system", "power", "hibernation", "on"]);
        }
        SettingNotice {
            icon: "lock_open"
            text: turnOn.info.encrypted ? "" : Translation.tr("The disk is not encrypted: when hibernating, whoever takes it can read what was open, passwords included.")
        }
    }
}
