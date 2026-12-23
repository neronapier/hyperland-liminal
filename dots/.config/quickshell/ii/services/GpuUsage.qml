pragma Singleton
pragma ComponentBehavior: Bound

import qs.modules.common
import qs.modules.common.functions
import QtQuick
import Quickshell
import Quickshell.Io

/**
 * NVIDIA GPU usage via a single long-running process (one line of CSV per reading, or `asleep`).
 * A card that sleeps is not woken up to be shown: meanwhile it is as if there were none.
 */
Singleton {
    id: root

    property bool available: false
    property string name: "GPU"
    property real utilization: 0      // 0..1
    property real memoryUsed: 0       // MiB
    property real memoryTotal: 1      // MiB
    property real memoryFree: memoryTotal - memoryUsed
    property real memoryUsedPercentage: memoryTotal > 0 ? memoryUsed / memoryTotal : 0
    property real temperature: 0      // °C
    property real powerDraw: 0        // W
    property real powerLimit: 0       // W
    property real clockGraphics: 0    // MHz
    property real clockMemory: 0      // MHz
    property real fanSpeed: 0         // %

    readonly property int updateInterval: Config.options?.resources?.updateInterval ?? 3000

    function mibToGbString(mib) {
        return StringUtils.decimal(mib / 1024) + " GB";
    }

    function num(s) {
        const n = parseFloat(s);
        return isNaN(n) ? 0 : n;
    }

    Process {
        id: smiProc
        running: true
        environment: ({ LANG: "C", LC_ALL: "C" })
        command: ["liminal", "gpu", "usage", String(root.updateInterval)]
        stdout: SplitParser {
            onRead: line => {
                if (line === "asleep") root.available = false;
                const f = line.split(",").map(s => s.trim());
                if (f.length < 10) return;
                root.name = f[0].replace(/^NVIDIA\s+/, "");
                root.utilization = root.num(f[1]) / 100;
                root.memoryUsed = root.num(f[2]);
                root.memoryTotal = root.num(f[3]) || 1;
                root.temperature = root.num(f[4]);
                root.powerDraw = root.num(f[5]);
                root.powerLimit = root.num(f[6]);
                root.clockGraphics = root.num(f[7]);
                root.clockMemory = root.num(f[8]);
                root.fanSpeed = root.num(f[9]);
                root.available = true;
            }
        }
        onExited: (code, status) => {
            root.available = false;
            if (code !== 0) // 0: this computer has none
                restartTimer.start();
        }
    }

    // If it stops answering (driver reload, etc.), try again later
    Timer {
        id: restartTimer
        interval: 10000
        onTriggered: smiProc.running = true
    }
}
