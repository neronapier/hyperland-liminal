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
    property var clock: SystemClock {
        id: clock
        precision: {
            if (Config.options.time.secondPrecision || GlobalStates.screenLocked)
                return SystemClock.Seconds;
            return SystemClock.Minutes;
        }
    }
    property string time: Qt.locale().toString(clock.date, Config.options?.time.format ?? "hh:mm")
    property string shortDate: Qt.locale().toString(clock.date, Config.options?.time.shortDateFormat ?? "dd/MM")
    property string date: Qt.locale().toString(clock.date, Config.options?.time.dateWithYearFormat ?? "dd/MM/yyyy")
    property string longDate: Qt.locale().toString(clock.date, Config.options?.time.dateFormat ?? "dddd, dd/MM")
    property string collapsedCalendarFormat: Qt.locale().toString(clock.date, "dddd, " + Translation.tr("MMMM d"))
    property string uptime: "0h, 0m"
    readonly property bool twelveHours: /a/i.test((Config.options?.time.format ?? "hh:mm").replace(/'[^']*'/g, ""))
    readonly property string shortTimeFormat: twelveHours ? (/AP/.test(Config.options?.time.format ?? "") ? "h:mm AP" : "h:mm ap") : "hh:mm"
    // Like Date.getDay(): 0 is Sunday
    readonly property int firstDayOfWeek: (Config.options?.time.firstDayOfWeek ?? 0) > 0 ? Config.options.time.firstDayOfWeek % 7 : Qt.locale().firstDayOfWeek

    /** "07:30", as the user reads the time. */
    function clockText(time: string): string {
        const [h, m] = time.split(":").map(Number);
        return Qt.locale().toString(new Date(2000, 0, 1, h, m), shortTimeFormat);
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
