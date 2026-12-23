pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Dialogs
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Calendar")
    errorSource: change
    onErrorClosed: change.error = ""
    property string said

    readonly property var repeats: [
        { value: "none", name: Translation.tr("Does not repeat") },
        { value: "daily", name: Translation.tr("Every day") },
        { value: "weekly", name: Translation.tr("Every week") },
        { value: "monthly", name: Translation.tr("Every month") },
        { value: "yearly", name: Translation.tr("Every year") }
    ]
    readonly property var reminders: [
        { value: "", name: Translation.tr("No reminder") },
        { value: "0", name: Translation.tr("When it starts") },
        { value: "10", name: Translation.tr("10 minutes before") },
        { value: "30", name: Translation.tr("30 minutes before") },
        { value: "60", name: Translation.tr("1 hour before") },
        { value: "1440", name: Translation.tr("1 day before") }
    ]
    function dayText(date: var): string {
        const t = date.toLocaleDateString(Qt.locale(), Locale.LongFormat);
        return t.charAt(0).toUpperCase() + t.slice(1);
    }
    function dateOf(iso: string): date {
        const [y, m, d] = iso.split("T")[0].split("-").map(Number);
        return new Date(y, m - 1, d);
    }

    SystemCommand {
        id: change
        onDone: CalendarEvents.refresh()
    }

    SettingNotice {
        text: root.said
        icon: "check_circle"
        SettingButton {
            symbol: "close"
            tip: Translation.tr("Close")
            onClicked: root.said = ""
        }
    }

    SettingGroup {
        section: "month"
        MonthGrid {
            id: month
            Layout.fillWidth: true
            Layout.margins: 12
            cell: Math.min(50, column)
            column: Math.max(30, Math.floor(width / 7))
            onActivated: day => editor.edit(null)
        }
    }

    SettingGroup {
        title: root.dayText(month.selected)
        actions: SettingButton {
            symbol: "add"
            buttonText: Translation.tr("New event")
            onClicked: editor.edit(null)
        }
        readonly property var events: CalendarEvents.on(month.selected)
        id: dayGroup
        StyledText {
            visible: dayGroup.events.length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("Nothing planned")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: dayGroup.events
            SettingRow {
                id: event
                required property var modelData
                title: modelData.title
                icon: modelData.repeat && modelData.repeat !== "none" ? "event_repeat" : "event"
                subtitle: [modelData.wholeDay ? Translation.tr("All day")
                    : modelData.end !== modelData.start ? `${CalendarEvents.timeText(modelData)} – ${DateTime.clockText(modelData.end.split("T")[1])}` : CalendarEvents.timeText(modelData),
                    modelData.place, modelData.notes].filter(t => t).join(" · ")
                clickable: true
                onClicked: editor.edit(event.modelData)
            }
        }
    }

    SettingGroup {
        section: "file"
        title: Translation.tr("Take it to another place")
        description: Translation.tr("The calendar is kept in this computer, in iCalendar format, which Google Calendar, Outlook and others understand")
        SettingRow {
            icon: "download"
            title: Translation.tr("Import a calendar")
            clickable: true
            onClicked: importDialog.open()
        }
        SettingRow {
            icon: "upload"
            title: Translation.tr("Export the calendar")
            clickable: true
            onClicked: exportDialog.open()
        }
    }

    FileDialog {
        id: importDialog
        title: Translation.tr("Import a calendar")
        nameFilters: ["iCalendar (*.ics)"]
        onAccepted: change.ask(["liminal", "system", "calendar", "import", FileUtils.trimFileProtocol(decodeURIComponent(selectedFile))], null, r => root.said = Translation.tr("Events imported: %1").arg(r.imported))
    }
    FileDialog {
        id: exportDialog
        title: Translation.tr("Export the calendar")
        fileMode: FileDialog.SaveFile
        defaultSuffix: "ics"
        nameFilters: ["iCalendar (*.ics)"]
        // The file dialog has already asked before replacing.
        onAccepted: change.ask(["liminal", "system", "calendar", "export", FileUtils.trimFileProtocol(decodeURIComponent(selectedFile)), "--force"], null, () => root.said = Translation.tr("The calendar has been exported"))
    }

    SettingDialog {
        id: editor
        property var event: null
        property date from: new Date()
        property date to: new Date()
        property string repeat: "none"
        property string reminder: ""
        readonly property bool backwards: whole.checked ? editor.to < editor.from : CalendarEvents.iso(editor.to) + end.time < CalendarEvents.iso(editor.from) + start.time

        function edit(event) {
            editor.event = event;
            editor.error = "";
            // Of a repetition, the whole series is edited: from its first day.
            const origin = event ? event.origin : CalendarEvents.iso(month.selected);
            editor.from = root.dateOf(origin);
            const days = event ? Math.round((root.dateOf(event.lastDay) - root.dateOf(event.firstDay)) / 86400000) : 0;
            editor.to = new Date(editor.from.getFullYear(), editor.from.getMonth(), editor.from.getDate() + days);
            whole.checked = event?.wholeDay ?? false;
            const hour = String(Math.min(22, new Date().getHours() + 1)).padStart(2, "0");
            start.time = event && !event.wholeDay ? event.start.split("T")[1] : `${hour}:00`;
            end.time = event && !event.wholeDay ? event.end.split("T")[1] : `${String(Number(hour) + 1).padStart(2, "0")}:00`;
            title_.text = event?.title ?? "";
            place.text = event?.place ?? "";
            notes.text = event?.notes ?? "";
            editor.repeat = event?.repeat || "none";
            editor.reminder = event?.reminder === null || event?.reminder === undefined ? "" : String(event.reminder);
            editor.open();
        }
        title: editor.event ? Translation.tr("Edit the event") : Translation.tr("New event")
        busy: saving.busy
        acceptEnabled: title_.text.trim().length > 0 && !editor.backwards
        dialogWidth: 460
        onOpened: title_.focusInput()
        onAccepted: {
            const day = CalendarEvents.iso;
            const args = ["liminal", "system", "calendar", "save", title_.text.trim(),
                "--start", whole.checked ? day(editor.from) : `${day(editor.from)}T${start.time}`,
                "--end", whole.checked ? day(editor.to) : `${day(editor.to)}T${end.time}`,
                "--repeat", editor.repeat, "--reminder", editor.reminder, "--place", place.text.trim(), "--notes", notes.text.trim()];
            saving.ask(editor.event ? [...args, "--uid", editor.event.uid] : args);
        }
        SystemCommand {
            id: saving
            onDone: {
                CalendarEvents.refresh();
                editor.close();
            }
            onFailed: error => editor.error = error
        }
        DateDialog {
            id: dayPicker
            property bool isEnd: false
            title: isEnd ? Translation.tr("Ends") : Translation.tr("Starts")
            onPicked: day => {
                if (isEnd) {
                    editor.to = day;
                    return;
                }
                const length = editor.to - editor.from;
                editor.from = day;
                editor.to = new Date(day.getTime() + Math.max(0, length));
            }
        }

        SettingField {
            id: title_
            label: Translation.tr("Title")
            input.maximumLength: 200
            onAccepted: editor.submit()
        }
        RowLayout {
            Layout.fillWidth: true
            StyledText {
                Layout.fillWidth: true
                text: Translation.tr("All day")
                color: Appearance.colors.colOnSurface
            }
            StyledSwitch {
                id: whole
                activeFocusOnTab: true
                Accessible.name: Translation.tr("All day")
                FocusRing { radius: height / 2 }
            }
        }
        component When: RowLayout {
            id: when
            property string label
            property bool isEnd: false
            readonly property date day: when.isEnd ? editor.to : editor.from
            Layout.fillWidth: true
            StyledText {
                Layout.preferredWidth: 70
                text: when.label
                color: Appearance.colors.colOnSurface
            }
            SettingButton {
                symbol: "calendar_month"
                buttonText: Qt.locale().toString(when.day, "ddd d MMM yyyy")
                onClicked: {
                    dayPicker.isEnd = when.isEnd;
                    dayPicker.day = when.day;
                    dayPicker.open();
                }
            }
            Item { Layout.fillWidth: true }
        }
        When {
            label: Translation.tr("Starts")
            TimeField { id: start; visible: !whole.checked }
        }
        When {
            label: Translation.tr("Ends")
            isEnd: true
            TimeField { id: end; visible: !whole.checked }
        }
        StyledText {
            visible: editor.backwards
            text: Translation.tr("It ends before it starts")
            color: Appearance.colors.colError
            font.pixelSize: Appearance.font.pixelSize.smallie
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            StyledComboBox {
                model: root.repeats
                textRole: "name"
                currentIndex: root.repeats.findIndex(r => r.value === editor.repeat)
                Accessible.name: Translation.tr("Repeat")
                onActivated: index => editor.repeat = root.repeats[index].value
            }
            StyledComboBox {
                model: root.reminders
                textRole: "name"
                currentIndex: Math.max(0, root.reminders.findIndex(r => r.value === editor.reminder))
                Accessible.name: Translation.tr("Reminder")
                onActivated: index => editor.reminder = root.reminders[index].value
            }
        }
        SettingField {
            id: place
            label: Translation.tr("Place")
            onAccepted: editor.submit()
        }
        SettingField {
            id: notes
            label: Translation.tr("Notes")
            onAccepted: editor.submit()
        }
        RowLayout {
            visible: editor.event !== null
            spacing: 6
            SettingButton {
                symbol: "delete"
                danger: true
                buttonText: Translation.tr("Delete")
                onClicked: {
                    change.ask(["liminal", "system", "calendar", "remove", editor.event.uid]);
                    editor.close();
                }
            }
            SettingButton {
                visible: editor.repeat !== "none" && editor.event?.repeat === editor.repeat
                danger: true
                buttonText: Translation.tr("Only this day")
                onClicked: {
                    change.ask(["liminal", "system", "calendar", "remove", editor.event.uid, "--only", editor.event.firstDay]);
                    editor.close();
                }
            }
        }
    }
}
