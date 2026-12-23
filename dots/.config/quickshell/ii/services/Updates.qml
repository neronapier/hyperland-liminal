pragma Singleton

import qs.modules.common
import QtQuick
import Quickshell
import Quickshell.Io

/**
 * How many updates there are. Looking for them does not need permission and does not touch the system.
 */
Singleton {
    id: root

    readonly property bool available: root.count > 0
    property alias checking: checkUpdatesProc.running
    property int count: 0

    readonly property bool updateAdvised: available && count > Config.options.updates.adviseUpdateThreshold
    readonly property bool updateStronglyAdvised: available && count > Config.options.updates.stronglyAdviseUpdateThreshold

    function load() {}
    function refresh() {
        checkUpdatesProc.running = true;
        firmwareProc.look([]);
    }

    Timer {
        interval: Config.options.updates.checkInterval * 60 * 1000
        repeat: true
        running: Config.ready && Config.options.updates.enableCheck
        onTriggered: root.refresh()
    }

    // At the start of the session, what cannot wait: a copy was started, or something was cut halfway
    Timer {
        interval: 6000
        running: Config.ready
        onTriggered: {
            noticeProc.running = true;
            firmwareProc.look(["--result"]);
        }
    }
    // And then the updates, without competing with the rest of the start
    Timer {
        interval: 60000
        running: Config.ready && Config.options.updates.enableCheck
        onTriggered: root.refresh()
    }

    Process {
        id: noticeProc
        command: ["liminal", "apps", "notice"]
    }

    // It decides by itself if it is time to look, and what has already been said
    Process {
        id: firmwareProc
        function look(options: var) {
            if (!firmwareProc.running) firmwareProc.exec(["liminal", "system", "firmware", "notice", ...options]);
        }
    }

    Process {
        id: checkUpdatesProc
        command: ["liminal", "apps", "updates"]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    root.count = JSON.parse(text).count;
                } catch (e) {
                    return; // Without connection it stays as it was
                }
                noticeProc.running = true;
            }
        }
    }
}
