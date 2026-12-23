import QtQuick
import Quickshell
import Quickshell.Io
import qs.services
import qs.modules.common

/**
 * The program around a small window (viewer, calculator, camera…). `liminal` starts it with what to open in
 * LIMINAL_OPEN and, if it is already running, says it through `target`.
 */
ShellRoot {
    id: root
    required property string target
    /** A window with the properties `place`, what it has to show, and `signal finished()`. */
    required property Component window
    /** Another call brings the same window to the front instead of opening another one. */
    property bool single: true
    property var windows: []

    function show(text: string): bool {
        let place = {};
        try {
            place = JSON.parse(text);
        } catch (e) {}
        if (root.single && root.windows.length > 0) {
            root.windows[0].raise();
            root.windows[0].requestActivate();
            return true;
        }
        const made = root.window.createObject(null, { place: place });
        if (!made) {
            console.error(root.window.errorString());
            return false;
        }
        made.finished.connect(() => {
            root.windows = root.windows.filter(w => w !== made);
            made.destroy();
            if (root.windows.length === 0) Qt.quit();
        });
        root.windows = [...root.windows, made];
        return true;
    }

    property bool started: false
    function start() {
        if (root.started || !Config.ready) return;
        root.started = true;
        if (!root.show(Quickshell.env("LIMINAL_OPEN") ?? "{}")) Qt.exit(1);
    }
    Component.onCompleted: {
        Quickshell.watchFiles = false; // A reload would lose what has not been saved
        MaterialThemeLoader.reapplyTheme();
        root.start();
    }
    Connections {
        target: Config
        function onReadyChanged() {
            root.start();
        }
    }

    IpcHandler {
        target: root.target
        function open(what: string): bool {
            return root.show(what);
        }
        function ready(): bool {
            return root.started;
        }
    }
}
