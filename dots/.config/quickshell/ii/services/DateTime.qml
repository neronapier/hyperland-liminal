pragma Singleton
pragma ComponentBehavior: Bound
import qs
import qs.modules.common
import QtQuick
import Quickshell
import Quickshell.Io

/**
 * A nice wrapper for date and time strings.
 */
Singleton {
    id: root
    /** The time zone is another one, or the clock has jumped. */
    signal changed()
    property var clock: SystemClock {
        id: clock
        precision: {
            if (Config.options.time.secondPrecision || GlobalStates.screenLocked)
                return SystemClock.Seconds;
            return SystemClock.Minutes;
        }
    }

    // The clock only looks at the time when a minute ends, and the engine keeps the time zone it started with.
    Process {
        id: watcher
        running: true
        command: ["liminal", "system", "time", "watch"]
        stdout: SplitParser {
            onRead: {
                Date.timeZoneUpdated();
                clock.enabled = false;
                clock.enabled = true;
                root.changed();
            }
        }
    }

    property string time: Translation.locale.toString(clock.date, Config.options?.time.format ?? "hh:mm")
    property string shortDate: Translation.locale.toString(clock.date, Config.options?.time.shortDateFormat ?? "dd/MM")
    property string date: Translation.locale.toString(clock.date, Config.options?.time.dateWithYearFormat ?? "dd/MM/yyyy")
    property string longDate: Translation.locale.toString(clock.date, Config.options?.time.dateFormat ?? "dddd, dd/MM")
    property string collapsedCalendarFormat: Translation.locale.toString(clock.date, "dddd, " + Translation.tr("MMMM d"))
    property string uptime: "0h, 0m"
    readonly property bool twelveHours: /a/i.test((Config.options?.time.format ?? "hh:mm").replace(/'[^']*'/g, ""))
    readonly property string shortTimeFormat: twelveHours ? (/AP/.test(Config.options?.time.format ?? "") ? "h:mm AP" : "h:mm ap") : "hh:mm"
    // Like Date.getDay(): 0 is Sunday
    readonly property int firstDayOfWeek: (Config.options?.time.firstDayOfWeek ?? 0) > 0 ? Config.options.time.firstDayOfWeek % 7 : Translation.locale.firstDayOfWeek

    /** "07:30", as the user reads the time. */
    function clockText(time: string): string {
        const [h, m] = time.split(":").map(Number);
        return Translation.locale.toString(new Date(2000, 0, 1, h, m), shortTimeFormat);
    }

    Timer {
        interval: 10
        running: true
        repeat: true
        onTriggered: {
            fileUptime.reload();
            const textUptime = fileUptime.text();
            const uptimeSeconds = Number(textUptime.split(" ")[0] ?? 0);

            // Convert seconds to days, hours, and minutes
            const days = Math.floor(uptimeSeconds / 86400);
            const hours = Math.floor((uptimeSeconds % 86400) / 3600);
            const minutes = Math.floor((uptimeSeconds % 3600) / 60);

            // Build the formatted uptime string
            let formatted = "";
            if (days > 0)
                formatted += `${days}d`;
            if (hours > 0)
                formatted += `${formatted ? ", " : ""}${hours}h`;
            if (minutes > 0 || !formatted)
                formatted += `${formatted ? ", " : ""}${minutes}m`;
            uptime = formatted;
            interval = Config.options?.resources?.updateInterval ?? 3000;
        }
    }

    FileView {
        id: fileUptime

        path: "/proc/uptime"
    }
}
