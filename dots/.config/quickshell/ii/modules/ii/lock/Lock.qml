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

    /** If the interface closed with the screen locked, the workspace in use is the one with nothing. */
    function realWorkspace(id: int): int {
        return id > 2147483647 / 2 ? 2147483647 - id : id;
    }

    Timer {
        id: restoreTimer
        interval: 150
        repeat: false
        onTriggered: Quickshell.execDetached(["liminal", "lock", "back"])
    }

    lockSurface: LockSurface {
        context: root.context
    }

    // A single batch, so we don't race multiple hyprctl calls
    Connections {
        target: GlobalStates
        function onScreenLockedChanged() {
            if (GlobalStates.screenLocked) {
                // Each monitor goes to a workspace with nothing, whose number says which one it was in. `liminal lock back` undoes it.
                const orders = []
                const focused = Hyprland.focusedMonitor?.name
                // The last one keeps the keyboard
                const names = Quickshell.screens.map(s => s.name).sort((a, b) => (a === focused) - (b === focused))
                for (const mon of names) {
                    var mData = HyprlandData.monitors.find(m => m.name === mon)
                    if (mData?.activeWorkspace == undefined) {
                        return;
                    }
                    var ws = root.realWorkspace(mData?.activeWorkspace?.id ?? 1)
                    orders.push(`dispatch hl.dsp.focus({monitor="${mon}"})`, `dispatch hl.dsp.focus({workspace=${2147483647 - ws}})`)
                }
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
