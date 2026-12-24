pragma Singleton

import qs.modules.common
import QtQuick
import Quickshell
import Quickshell.Hyprland
import Quickshell.Io

/**
 * Turns the built-in screen as the computer is held. Without a sensor, the program ends at once and is not started again.
 */
Singleton {
    id: root

    readonly property bool wanted: Config.ready && Config.options.screen.autoRotate

    function load() {}
    function start() {
        if (root.wanted) follower.running = true;
    }
    onWantedChanged: follower.running = root.wanted

    // Hyprland goes back to what is written when it reads its settings again, and the sensor only speaks when it is moved.
    Connections {
        target: Hyprland
        function onRawEvent(event) {
            if (["configreloaded", "monitoraddedv2"].includes(event.name) && follower.running) again.restart();
        }
    }
    Timer {
        id: again
        interval: 1000
        onTriggered: {
            follower.restarting = follower.running;
            follower.running = false;
        }
    }

    Process {
        id: follower
        property bool restarting: false
        command: ["liminal", "system", "displays", "follow"]
        onExited: code => {
            const now = follower.restarting;
            follower.restarting = false;
            if (now) root.start();
            else if (code !== 0 && root.wanted) retry.start();
        }
    }
    Timer {
        id: retry
        interval: 30000
        onTriggered: root.start()
    }

    // Settings calls it after installing what reads the sensor.
    IpcHandler {
        target: "autoRotation"

        function start(): void {
            root.start();
        }
    }
}
