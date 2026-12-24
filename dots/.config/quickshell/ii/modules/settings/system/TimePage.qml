pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Date and time")
    loading: !status.loaded && status.error.length === 0
    errorSource: change
    error: status.error
    onErrorClosed: change.error = status.error = ""

    readonly property var info: status.result ?? ({})
    property var zones: []
    property var offsets: ({})

    function refresh() {
        status.ask(["liminal", "system", "time"]);
        clocks.ask(["liminal", "system", "time", "offsets", ...Config.options.time.worldClocks]);
    }
    function offsetText(minutes: int): string {
        const m = Math.abs(minutes);
        return `UTC${minutes < 0 ? "−" : "+"}${Math.floor(m / 60)}${m % 60 ? ":" + String(m % 60).padStart(2, "0") : ""}`;
    }
    function zoneInfo(id: string): var {
        return root.zones.find(z => z.zone === id) ?? { zone: id, city: id.split("/").pop().replace(/_/g, " "), country: "", offset: 0 };
    }
    // The language's own short date and 24 or 12 hours, in the interface and in the programs that ask.
    function setTwelveHours(on: bool) {
        Config.options.time.format = on ? "h:mm ap" : "hh:mm";
        Quickshell.execDetached(["gsettings", "set", "org.gnome.desktop.interface", "clock-format", on ? "12h" : "24h"]);
        // Hyprlock, for those who lock with it, has its own
        Quickshell.execDetached(["sed", "-i", on ? "s/\\$TIME\\b/$TIME12/" : "s/\\$TIME12\\b/$TIME/", `${FileUtils.trimFileProtocol(Directories.config)}/hypr/hyprlock.conf`]);
    }

    Component.onCompleted: refresh()

    SystemCommand { id: status }
    SystemCommand {
        id: change
        onDone: root.refresh()
        onFailed: root.refresh()
    }
    SystemCommand {
        id: clocks
        onDone: result => root.offsets = result ?? ({})
    }
    SystemCommand {
        id: zoneList
        Component.onCompleted: ask(["liminal", "system", "time", "zones"])
        onDone: result => root.zones = result
    }
    Connections {
        target: DateTime
        function onChanged() {
            root.refresh();
        }
    }
    // Whether it is on time, and the options changed from outside
    Timer { interval: 30000; running: true; repeat: true; onTriggered: root.refresh() }

    SettingGroup {
        section: "clock"
        ColumnLayout {
            Layout.fillWidth: true
            Layout.topMargin: 16
            Layout.bottomMargin: 14
            spacing: 2
            StyledText {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                text: Translation.locale.toString(ticker.date, DateTime.shortTimeFormat)
                font.family: Appearance.font.family.numbers
                font.pixelSize: 52
                color: Appearance.colors.colOnLayer1
                SystemClock { id: ticker; precision: SystemClock.Seconds }
            }
            StyledText {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                text: {
                    const t = ticker.date.toLocaleDateString(Translation.locale, Locale.LongFormat);
                    return t.charAt(0).toUpperCase() + t.slice(1);
                }
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        SettingRow {
            icon: "public"
            title: Translation.tr("Time zone")
            subtitle: {
                const z = root.zoneInfo(root.info.zone ?? "");
                return `${z.city}${z.country ? ", " + z.country : ""} (${root.offsetText(root.info.offset ?? 0)})`;
            }
            clickable: true
            onClicked: zonePicker.pick(root.info.zone, zone => change.ask(["liminal", "system", "time", "set-zone", zone]))
        }
        SettingSwitch {
            icon: "cloud_sync"
            title: Translation.tr("Automatic time")
            subtitle: !root.info.canBeAutomatic ? Translation.tr("This computer has no service that sets the time")
                : !root.info.automatic ? Translation.tr("The time is set by hand")
                : root.info.synchronized ? Translation.tr("The clock is on time")
                : Translation.tr("Waiting for the internet to set the clock")
            enabled: root.info.canBeAutomatic ?? false
            checked: root.info.automatic ?? false
            busy: change.busy
            onChanged: on => change.ask(["liminal", "system", "time", "ntp", on ? "on" : "off"])
        }
        SettingRow {
            visible: !(root.info.automatic ?? true)
            icon: "edit_calendar"
            title: Translation.tr("Set the date and time")
            clickable: true
            onClicked: {
                const now = new Date();
                manualGrid.pick(now);
                manualTime.time = Qt.formatTime(now, "HH:mm");
                manual.open();
            }
        }
    }

    SettingGroup {
        section: "format"
        title: Translation.tr("Format")
        SettingSwitch {
            icon: "history_toggle_off"
            title: Translation.tr("24-hour clock")
            subtitle: Translation.tr("Now it reads %1").arg(Translation.locale.toString(ticker.date, DateTime.shortTimeFormat))
            checked: !DateTime.twelveHours
            onChanged: on => root.setTwelveHours(!on)
        }
        SettingChoice {
            icon: "calendar_view_week"
            title: Translation.tr("First day of the week")
            value: Config.options.time.firstDayOfWeek
            options: [0, 1, 6, 7].map(d => {
                const name = Translation.locale.dayName((d || Translation.locale.firstDayOfWeek) % 7);
                return { value: d, name: d === 0 ? Translation.tr("Automatic (%1)").arg(name) : name.charAt(0).toUpperCase() + name.slice(1) };
            })
            onPicked: value => Config.options.time.firstDayOfWeek = value
        }
    }

    SettingGroup {
        section: "world"
        title: Translation.tr("World clocks")
        description: Translation.tr("They also appear when opening the clock of the bar")
        actions: SettingButton {
            symbol: "add"
            buttonText: Translation.tr("Add")
            onClicked: zonePicker.pick("", zone => {
                if (!Config.options.time.worldClocks.includes(zone)) Config.options.time.worldClocks = [...Config.options.time.worldClocks, zone];
                root.refresh();
            })
        }
        StyledText {
            visible: Config.options.time.worldClocks.length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("Add the cities whose time you want to have at hand")
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel { values: [...Config.options.time.worldClocks] }
            SettingRow {
                id: clockRow
                required property string modelData
                readonly property var info: root.zoneInfo(modelData)
                readonly property int offset: root.offsets[modelData] ?? 0
                title: info.city
                subtitle: {
                    const hours = (offset - (root.info.offset ?? 0)) / 60;
                    const text = `${Math.abs(hours).toLocaleString(Qt.locale(), "f", hours % 1 ? 1 : 0)} h`;
                    const gap = hours === 0 ? Translation.tr("same time as here") : hours > 0 ? Translation.tr("%1 ahead").arg(text) : Translation.tr("%1 behind").arg(text);
                    return info.country ? `${info.country} · ${gap}` : gap;
                }
                StyledText {
                    text: {
                        const here = ticker.date;
                        return Translation.locale.toString(new Date(here.getTime() + (clockRow.offset - (root.info.offset ?? 0)) * 60000), DateTime.shortTimeFormat);
                    }
                    font.pixelSize: Appearance.font.pixelSize.larger
                    font.family: Appearance.font.family.numbers
                    color: Appearance.colors.colOnLayer1
                }
                SettingButton {
                    symbol: "delete"
                    tip: Translation.tr("Remove %1").arg(clockRow.info.city)
                    onClicked: Config.options.time.worldClocks = Config.options.time.worldClocks.filter(z => z !== clockRow.modelData)
                }
            }
        }
    }

    SettingPicker {
        id: zonePicker
        property var then: null
        function pick(current, then) {
            zonePicker.value = current;
            zonePicker.then = then;
            zonePicker.open();
        }
        title: Translation.tr("Time zone")
        searchHint: Translation.tr("City or country")
        items: root.zones.map(z => ({ name: z.city, detail: `${z.country}  ${root.offsetText(z.offset)}`, value: z.zone, search: z.zone }))
        onPicked: value => zonePicker.then(value)
    }
    SettingDialog {
        id: manual
        title: Translation.tr("Set the date and time")
        dialogWidth: 360
        onAccepted: {
            manual.close();
            change.ask(["liminal", "system", "time", "set", `${CalendarEvents.iso(manualGrid.selected)}T${manualTime.time}`]);
        }
        MonthGrid {
            id: manualGrid
            Layout.alignment: Qt.AlignHCenter
        }
        TimeField {
            id: manualTime
            Layout.alignment: Qt.AlignHCenter
        }
    }
}
