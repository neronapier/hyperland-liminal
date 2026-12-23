import qs.modules.common
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Services.Pipewire
pragma Singleton
pragma ComponentBehavior: Bound

/**
 * Handles EasyEffects active state and presets.
 */
Singleton {
    id: root

    property bool available: false
    property bool active: false

    function fetchActiveState() {
        stateProc.running = true
    }

    function disable() {
        root.active = false
        Quickshell.execDetached(["liminal", "effects", "off"])
    }

    function enable() {
        root.active = true
        Quickshell.execDetached(["liminal", "effects", "on"])
    }

    function toggle() {
        if (root.active) {
            root.disable()
        } else {
            root.enable()
        }
    }

    Process {
        id: stateProc
        running: true
        command: ["liminal", "effects"]
        stdout: StdioCollector {
            onStreamFinished: {
                if (!text) return
                const state = JSON.parse(text)
                root.available = state.available
                root.active = state.active
            }
        }
    }
}
