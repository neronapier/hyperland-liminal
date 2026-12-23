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

    /** More than one person has an account here. */
    readonly property bool severalUsers: accounts.text().split("\n").filter(line => {
        const [, , uid, , , , shell] = line.split(":");
        return uid >= 1000 && uid < 60000 && !/(nologin|false)$/.test(shell);
    }).length > 1

    FileView {
        id: accounts
        path: "/etc/passwd"
        watchChanges: true
        onFileChanged: reload()
    }

    function refresh() {
        packageManagerRunning = false;
        downloadRunning = false;
        detectProc.running = false;
        detectProc.running = true;
    }

    Process {
        id: detectProc
        command: ["liminal", "session", "busy"]
        stdout: StdioCollector {
            onStreamFinished: {
                if (!text) return;
                const busy = JSON.parse(text);
                root.packageManagerRunning = busy.packages;
                root.downloadRunning = busy.downloads;
            }
        }
    }
}
