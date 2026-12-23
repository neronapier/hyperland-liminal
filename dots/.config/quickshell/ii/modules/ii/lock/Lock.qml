pragma ComponentBehavior: Bound
import qs
import qs.services
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.panels.lock
import QtQuick
import Quickshell
import Quickshell.Hyprland

LockScreen {
    id: root

    // Monitor name -> workspace id to restore on unlock (set when locking)
    property var savedWorkspaces: ({})

    /** If the interface closed with the screen locked, the workspace in use is the one with nothing. */
    function realWorkspace(id: int): int {
        return id > 2147483647 / 2 ? 2147483647 - id : id;
    }

    Timer {
        id: restoreTimer
        interval: 150
        repeat: false
        onTriggered: {
            const orders = []
            for (var j = 0; j < Quickshell.screens.length; ++j) {
                var monName = Quickshell.screens[j].name
                // It may have been locked before knowing about the monitors
                const now = HyprlandData.monitors.find(m => m.name === monName)?.activeWorkspace?.id
                var wsId = root.savedWorkspaces[monName] ?? (now === undefined ? undefined : root.realWorkspace(now))
                if (wsId !== undefined) {
                    orders.push(`dispatch hl.dsp.focus({monitor="${monName}"})`, `dispatch hl.dsp.focus({workspace=${wsId}})`)
                }
            }
            if (orders.length > 0) {
                Quickshell.execDetached(["hyprctl", "--batch", orders.join("; ")])
            }
        }
    }

    lockSurface: LockSurface {
        context: root.context
    }

    // Single batch for lock and unlock so we don't race multiple hyprctl calls
    Connections {
        target: GlobalStates
        function onScreenLockedChanged() {
            if (GlobalStates.screenLocked) {
                // Lock: save workspace per monitor and move all to temp workspace in one batch
                var next = {}
                const orders = []
                for (var i = 0; i < Quickshell.screens.length; ++i) {
                    var mon = Quickshell.screens[i].name
                    var mData = HyprlandData.monitors.find(m => m.name === mon)
                    if (mData?.activeWorkspace == undefined) {
                        return;
                    }
                    var ws = root.realWorkspace(mData?.activeWorkspace?.id ?? 1)
                    next[mon] = ws
                    orders.push(`dispatch hl.dsp.focus({monitor="${mon}"})`, `dispatch hl.dsp.focus({workspace=${2147483647 - ws}})`)
                }
                root.savedWorkspaces = next
                Quickshell.execDetached(["hyprctl", "--batch", orders.join("; ")])
            } else {
                restoreTimer.start()
            }
        }
    }

    // Push everything down (visual only; workspace switch is in Connections above)
    Variants {
        model: Quickshell.screens
        delegate: Scope {
            required property ShellScreen modelData
            property bool shouldPush: GlobalStates.screenLocked
            property string targetMonitorName: modelData.name
            property int verticalMovementDistance: modelData.height
            property int horizontalSqueeze: modelData.width * 0.2
        }
    }
}
