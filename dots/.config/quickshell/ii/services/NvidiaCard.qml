pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io

/**
 * Programs opened with the NVIDIA card in computers with two. Asking also brings up to date the entries that remember it.
 */
Singleton {
    id: root

    /** There is one besides the card of the screen, and it can be used. */
    property bool available: false
    /** Those that are always opened with it. */
    property list<string> programs: []
    readonly property bool busy: change.running
    property string error

    function load() {}
    function always(id: string): bool {
        return root.programs.includes(id);
    }
    function open(id: string) {
        Quickshell.execDetached(["liminal", "system", "graphics", "open", "--", id]);
    }
    function set(id: string, on: bool) {
        if (change.running) return;
        root.error = "";
        change.exec(["liminal", "system", "graphics", "set", "--", id, on ? "on" : "off"]);
    }

    Component.onCompleted: ask.running = true
    // A program that has been installed, updated or removed, or a choice made in another window.
    Connections {
        target: DesktopEntries
        function onApplicationsChanged() { soon.restart(); }
    }
    Timer {
        id: soon
        interval: 1500
        onTriggered: ask.running = true
    }
    Process {
        id: ask
        command: ["liminal", "system", "graphics"]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    const now = JSON.parse(text);
                    root.available = now.available;
                    root.programs = now.programs;
                } catch (e) {}
            }
        }
    }
    Process {
        id: change
        stderr: StdioCollector { id: why }
        onExited: code => {
            const text = why.text.trim().split("\n").pop().replace(/^liminal: /, "");
            if (code !== 0) root.error = text.charAt(0).toUpperCase() + text.slice(1);
            ask.running = true;
        }
    }
}
