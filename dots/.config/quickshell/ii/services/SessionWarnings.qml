pragma Singleton

import qs.modules.common
import qs.modules.common.functions
import QtQuick
import Quickshell
import Quickshell.Io

Singleton {
    id: root

    property bool packageManagerRunning: false
    property bool downloadRunning: false
    property bool canSwitchUser: false // Someone else has an account, and the screen to enter can be opened

    function refresh() {
        packageManagerRunning = false;
        downloadRunning = false;
        detectProc.running = false;
        detectProc.running = true;
    }

    Process {
        id: detectProc
        command: ["liminal", "session", "menu"]
        stdout: StdioCollector {
            onStreamFinished: {
                if (!text) return;
                const now = JSON.parse(text);
                root.packageManagerRunning = now.packages;
                root.downloadRunning = now.downloads;
                root.canSwitchUser = now.switch;
            }
        }
    }
}
