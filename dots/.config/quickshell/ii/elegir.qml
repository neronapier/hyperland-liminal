//@ pragma UseQApplication
//@ pragma AppId liminal-elegir
//@ pragma Env QS_NO_RELOAD_POPUP=1
//@ pragma Env QT_QUICK_CONTROLS_STYLE=Basic
//@ pragma Env QT_QUICK_FLICKABLE_WHEEL_DECELERATION=10000

// The dialog to open and save files of every program. `liminal files portal` starts it, says through its socket what each
// program asks for, and hears the answers there. Without the socket nobody is waiting, so it ends.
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
    property var early: [] // Asked before the engine was ready

    function attend(request) {
        if (request.do === "close") {
            root.windows.find(w => w.request.id === request.id)?.dismiss();
            root.early = root.early.filter(r => r.id !== request.id);
        } else if (!FilesEngine.ready) {
            root.early = [...root.early, request];
        } else {
            root.show(request);
        }
    }

    function show(request) {
        const window = windowComponent.createObject(null, { request: request });
        if (!window) {
            console.error(windowComponent.errorString());
            Qt.exit(1); // Another dialog attends to the program
            return;
        }
        window.answered.connect(answer => root.say(Object.assign({ id: request.id, ev: "answer" }, answer)));
        window.closed.connect(() => {
            root.windows = root.windows.filter(w => w !== window);
            window.destroy();
        });
        root.windows = [...root.windows, window];
        root.say({ id: request.id, ev: "shown" });
    }

    function say(what) {
        link.write(JSON.stringify(what) + "\n");
        link.flush();
    }

    Component.onCompleted: {
        // A reload would lose what is being chosen.
        Quickshell.watchFiles = false;
        MaterialThemeLoader.reapplyTheme();
    }

    Connections {
        target: FilesEngine
        function onReadyChanged() {
            if (!FilesEngine.ready) return;
            root.early.forEach(r => root.show(r));
            root.early = [];
        }
    }

    Socket {
        id: link
        path: Quickshell.env("LIMINAL_PICKER") ?? ""
        connected: true
        parser: SplitParser {
            onRead: line => root.attend(JSON.parse(line))
        }
        onConnectionStateChanged: if (!connected) Qt.quit()
        onError: Qt.quit()
    }

    Component {
        id: windowComponent
        PickerWindow {}
    }
}
