pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Alarms and timers")
    error: Alarms.error
    onErrorClosed: Alarms.error = ""

    SystemClock { id: ticker; precision: SystemClock.Seconds }

    function span(seconds: int): string {
        const s = Math.max(0, seconds);
        const two = n => String(n).padStart(2, "0");
        return s >= 3600 ? `${Math.floor(s / 3600)}:${two(Math.floor(s / 60) % 60)}:${two(s % 60)}` : `${Math.floor(s / 60)}:${two(s % 60)}`;
    }
    function lengthText(seconds: int): string {
        const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
        return [h ? `${h} h` : "", m ? `${m} min` : "", s ? `${s} s` : ""].filter(t => t).join(" ");
    }
    function untilText(when: int): string {
        const minutes = Math.max(1, Math.round((when - ticker.date.getTime() / 1000) / 60));
        const [d, h, m] = [Math.floor(minutes / 1440), Math.floor(minutes / 60) % 24, minutes % 60];
        return Translation.tr("Rings in %1").arg([d ? `${d} d` : "", h ? `${h} h` : "", m && !d ? `${m} min` : ""].filter(t => t).join(" "));
    }

    SettingGroup {
        visible: Alarms.ringing.length > 0
        title: Translation.tr("Ringing now")
        Repeater {
            model: Alarms.ringing
            SettingRow {
                id: ringing
                required property var modelData
                icon: modelData.kind === "timer" ? "timer" : "alarm"
                title: modelData.label || (modelData.kind === "timer" ? Translation.tr("Timer") : Translation.tr("Alarm"))
                SettingButton {
                    buttonText: Translation.tr("Snooze 10 min")
                    onClicked: Alarms.snooze(ringing.modelData.id)
                }
                SettingButton {
                    primary: true
                    buttonText: Translation.tr("Stop")
                    onClicked: Alarms.stop(ringing.modelData.id)
                }
            }
        }
    }

    SettingGroup {
        section: "alarms"
        title: Translation.tr("Alarms")
        description: Translation.tr("They ring even if the session is locked. With the computer suspended or off, they do not ring: you will be told on returning.")
        actions: SettingButton {
            symbol: "add"
            buttonText: Translation.tr("Add")
            onClicked: editor.edit(null)
        }
        StyledText {
            visible: Alarms.alarms.length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("There are no alarms yet")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel {
                values: [...Alarms.alarms].sort((a, b) => a.time.localeCompare(b.time))
                objectProp: "id"
            }
            SettingRow {
                id: alarm
                required property var modelData
                leading: StyledText {
                    id: hourText
                    text: DateTime.clockText(alarm.modelData.time)
                    font.pixelSize: 26
                    font.family: Appearance.font.family.numbers
                    font.features: ({ "tnum": 1 })
                    Layout.minimumWidth: widest.width
                    TextMetrics { id: widest; text: DateTime.clockText("22:00"); font: hourText.font }
                    color: alarm.modelData.enabled ? Appearance.colors.colOnLayer1 : Appearance.colors.colOnSurfaceVariant
                }
                title: modelData.label || Alarms.daysText(modelData.days)
                subtitle: [modelData.label ? Alarms.daysText(modelData.days) : "", modelData.enabled && modelData.next ? root.untilText(modelData.next) : ""].filter(t => t).join(" · ")
                SettingButton {
                    symbol: "edit"
                    tip: Translation.tr("Edit")
                    onClicked: editor.edit(alarm.modelData)
                }
                SettingButton {
                    symbol: "delete"
                    tip: Translation.tr("Delete")
                    onClicked: Alarms.remove(alarm.modelData.id)
                }
                StyledSwitch {
                    checked: alarm.modelData.enabled
                    activeFocusOnTab: true
                    Accessible.name: `${alarm.title} ${DateTime.clockText(alarm.modelData.time)}`
                    onToggled: Alarms.enable(alarm.modelData.id, checked)
                    FocusRing { radius: height / 2 }
                }
            }
        }
    }

    SettingGroup {
        section: "timers"
        title: Translation.tr("Timers")
        Repeater {
            model: ScriptModel {
                values: [...Alarms.timers]
                objectProp: "id"
            }
            SettingRow {
                id: timer
                required property var modelData
                readonly property bool running: modelData.end !== undefined
                readonly property int remaining: running ? modelData.end - Math.floor(ticker.date.getTime() / 1000) : modelData.left
                leading: StyledText {
                    text: root.span(timer.remaining)
                    font.pixelSize: 26
                    font.family: Appearance.font.family.numbers
                    font.features: ({ "tnum": 1 })
                    color: timer.running ? Appearance.colors.colOnLayer1 : Appearance.colors.colOnSurfaceVariant
                }
                title: modelData.label || Translation.tr("Timer")
                subtitle: running ? Translation.tr("of %1").arg(root.lengthText(modelData.length)) : Translation.tr("Paused")
                SettingButton {
                    symbol: timer.running ? "pause" : "play_arrow"
                    tip: timer.running ? Translation.tr("Pause") : Translation.tr("Resume")
                    onClicked: Alarms.pause(timer.modelData.id)
                }
                SettingButton {
                    symbol: "close"
                    tip: Translation.tr("Cancel the timer")
                    onClicked: Alarms.remove(timer.modelData.id)
                }
            }
        }
        SettingRow {
            icon: "timer"
            title: Translation.tr("New timer")
            Repeater {
                model: [5, 10, 25]
                SettingButton {
                    required property int modelData
                    buttonText: `${modelData} min`
                    onClicked: Alarms.startTimer(modelData * 60, "")
                }
            }
            SettingButton {
                buttonText: Translation.tr("Other…")
                onClicked: custom.open()
            }
        }
    }

    SettingDialog {
        id: editor
        property var alarm: null
        function edit(alarm) {
            editor.alarm = alarm;
            hour.time = alarm?.time ?? "07:00";
            label.text = alarm?.label ?? "";
            days.days = [...(alarm?.days ?? [])];
            editor.open();
        }
        title: editor.alarm ? Translation.tr("Edit the alarm") : Translation.tr("New alarm")
        onOpened: hour.children[0].forceActiveFocus()
        onAccepted: {
            if (editor.alarm) Alarms.edit(editor.alarm.id, hour.time, label.text.trim(), days.days);
            else Alarms.add(hour.time, label.text.trim(), days.days);
            editor.close();
        }
        TimeField {
            id: hour
            Layout.alignment: Qt.AlignHCenter
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 6
            StyledText {
                text: Translation.tr("Repeat")
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
            }
            DayPicker { id: days }
            StyledText {
                text: Alarms.daysText(days.days)
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        SettingField {
            id: label
            label: Translation.tr("Name (optional)")
            input.maximumLength: 80
            onAccepted: editor.submit()
        }
    }

    SettingDialog {
        id: custom
        title: Translation.tr("New timer")
        acceptText: Translation.tr("Start")
        dialogWidth: 380
        readonly property int seconds: h.value * 3600 + m.value * 60 + s.value
        acceptEnabled: custom.seconds > 0
        onAccepted: {
            Alarms.startTimer(custom.seconds, name.text.trim());
            custom.close();
        }
        component Part: ColumnLayout {
            property alias value: spin.value
            property alias to: spin.to
            property string name
            spacing: 4
            StyledSpinBox {
                id: spin
                from: 0
                to: 59
                Accessible.name: parent.name
            }
            StyledText {
                Layout.alignment: Qt.AlignHCenter
                text: parent.name
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        RowLayout {
            Layout.alignment: Qt.AlignHCenter
            spacing: 10
            Part { id: h; to: 23; name: Translation.tr("Hours") }
            Part { id: m; value: 15; name: Translation.tr("Minutes") }
            Part { id: s; name: Translation.tr("Seconds") }
        }
        SettingField {
            id: name
            label: Translation.tr("Name (optional)")
            input.maximumLength: 80
            onAccepted: custom.submit()
        }
    }
}
