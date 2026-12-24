//@ pragma UseQApplication
//@ pragma AppId liminal-archivos
//@ pragma Env QS_NO_RELOAD_POPUP=1
//@ pragma Env QT_QUICK_CONTROLS_STYLE=Basic
//@ pragma Env QT_QUICK_FLICKABLE_WHEEL_DECELERATION=10000

// Archivos, the file manager. It is opened with `liminal files open`: a second call opens another window
// of this same program instead of starting it again.
import QtQuick
import QtQuick.Controls // Before any other, or Qt may start with the Material style
import Quickshell
import Quickshell.Io
import qs.services
import qs.modules.common
import qs.modules.archivos

ShellRoot {
    id: root
    property var windows: []
    property bool started: false

    function open(places) {
        for (const place of places.length > 0 ? places : [{ uri: "", select: [] }]) {
            const window = windowComponent.createObject(null, { place: place });
            if (!window) {
                console.error(windowComponent.errorString());
                continue;
            }
            window.closed.connect(() => root.forget(window));
            root.windows = [...root.windows, window];
        }
    }

    function forget(window) {
        root.windows = root.windows.filter(w => w !== window);
        window.destroy();
        root.quitIfDone();
    }

    // What is still being copied ends even without a window.
    function quitIfDone() {
        if (root.windows.length === 0 && !FilesEngine.busy) Qt.quit();
    }

    function parse(text) {
        try {
            return JSON.parse(text).places ?? [];
        } catch (e) {
            return [];
        }
    }

    Component.onCompleted: {
        // A reload would cut what is being copied.
        Quickshell.watchFiles = false;
        MaterialThemeLoader.reapplyTheme();
    }

    Connections {
        target: FilesEngine
        function onBusyChanged() {
            root.quitIfDone();
        }
        function onReadyChanged() {
            if (!FilesEngine.ready || root.started) return;
            root.started = true;
            root.open(root.parse(Quickshell.env("LIMINAL_OPEN") ?? "{}"));
        }
    }

    IpcHandler {
        target: "archivos"

        function open(places: string): bool {
            root.open(root.parse(places));
            return true;
        }
        function ready(): bool {
            return FilesEngine.ready;
        }
    }

    Component {
        id: windowComponent
        FilesWindow {}
    }
}
