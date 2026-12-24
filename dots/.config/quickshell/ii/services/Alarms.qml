pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io

/**
 * Alarms and countdowns. `liminal system alarm` keeps them and systemd makes them ring, so they
 * do not depend on the interface; here they are only shown and changed.
 */
Singleton {
    id: root
    property var state: ({})
    readonly property var alarms: state.alarms ?? []
    readonly property var timers: state.timers ?? []
    readonly property var ringing: state.ringing ?? []
    /** The next alarm of all, or null. */
    readonly property var next: alarms.filter(a => a.next).sort((a, b) => a.next - b.next)[0] ?? null
    property string error: ""

    function send(args: var) {
        change.exec(args);
    }
    function add(time: string, label: string, days: var) {
        send(["liminal", "system", "alarm", "add", time, "--label", label, "--days", days.join(",")]);
    }
    function edit(id: string, time: string, label: string, days: var) {
        send(["liminal", "system", "alarm", "edit", id, time, "--label", label, "--days", days.join(",")]);
    }
    function enable(id: string, on: bool) {
        send(["liminal", "system", "alarm", "set", id, on ? "on" : "off"]);
    }
    function remove(id: string) {
        send(["liminal", "system", "alarm", "remove", id]);
    }
    function startTimer(seconds: int, label: string) {
        send(["liminal", "system", "alarm", "timer", String(seconds), "--label", label]);
    }
    function pause(id: string) {
        send(["liminal", "system", "alarm", "pause", id]);
    }
    function stop(id: string) {
        send(["liminal", "system", "alarm", "stop", id]);
    }
    function snooze(id: string) {
        send(["liminal", "system", "alarm", "snooze", id]);
    }

    /** "Every day", "Mon, Wed" or "Once". */
    function daysText(days: var): string {
        const key = [...days].sort().join("");
        if (key === "") return Translation.tr("Once");
        if (key === "1234567") return Translation.tr("Every day");
        if (key === "12345") return Translation.tr("Monday to Friday");
        if (key === "67") return Translation.tr("Weekends");
        return [...days].sort().map(d => Translation.locale.dayName(d % 7, Locale.ShortFormat)).join(", ");
    }

    Process {
        id: change
        stderr: StdioCollector { id: said }
        onExited: code => {
            root.error = code === 0 ? "" : said.text.trim().replace(/^liminal: /, "");
            list.running = true;
        }
    }
    Process {
        id: list
        running: true
        command: ["liminal", "system", "alarm"]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    root.state = JSON.parse(text);
                } catch (e) {}
            }
        }
    }
    FileView {
        path: `${Quickshell.env("XDG_STATE_HOME") || Quickshell.env("HOME") + "/.local/state"}/liminal/alarms.json`
        watchChanges: true
        printErrors: false
        onFileChanged: list.running = true
    }
    // The date of the next alarm depends on the day and the time zone.
    Timer {
        interval: 60000
        running: true
        repeat: true
        onTriggered: list.running = true
    }
    Connections {
        target: DateTime
        function onChanged() {
            list.running = true;
        }
    }
}
