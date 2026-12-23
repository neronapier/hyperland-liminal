pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

/** Events of the user's calendar, an iCalendar file that `liminal system calendar` reads and writes. */
Singleton {
    id: root
    property var events: []
    property string from: ""
    property string to: ""

    function iso(date: var): string {
        return Qt.formatDate(date, "yyyy-MM-dd");
    }

    /** Keeps in `events` those between two dates: whoever shows a month asks for it. */
    function show(first: var, last: var) {
        const [a, b] = [iso(first), iso(last)];
        const now = iso(new Date());
        // Today and what follows are always there: the bar shows them.
        const soon = iso(new Date(Date.now() + 14 * 86400000));
        root.from = a < now ? a : now;
        root.to = b > soon ? b : soon;
        refresh();
    }
    function refresh() {
        if (list.running) list.again = true;
        else list.running = true;
    }
    function on(date: var): var {
        const day = iso(date);
        return root.events.filter(e => e.firstDay <= day && e.lastDay >= day);
    }
    function timeText(event: var): string {
        return event.wholeDay ? Translation.tr("All day") : DateTime.clockText(event.start.split("T")[1]);
    }
    readonly property var upcoming: {
        const now = Qt.formatDateTime(DateTime.clock.date, "yyyy-MM-ddTHH:mm");
        const day = now.split("T")[0];
        return root.events.filter(e => e.wholeDay ? e.lastDay >= day : e.end >= now).slice(0, 4);
    }

    Component.onCompleted: show(new Date(), new Date())

    Process {
        id: list
        property bool again: false
        command: ["liminal", "system", "calendar", root.from, root.to]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    root.events = JSON.parse(text);
                } catch (e) {}
            }
        }
        onExited: {
            if (!again) return;
            again = false;
            Qt.callLater(() => list.running = true);
        }
    }
    FileView {
        path: `${Quickshell.env("XDG_DATA_HOME") || Quickshell.env("HOME") + "/.local/share"}/liminal/calendar.ics`
        watchChanges: true
        printErrors: false
        onFileChanged: root.refresh()
    }
    readonly property string today: iso(DateTime.clock.date)
    onTodayChanged: if (root.from.length > 0) show(new Date(), new Date())
}
