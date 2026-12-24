pragma Singleton

import qs.modules.common
import QtQuick
import Quickshell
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

    Process {
        id: follower
        command: ["liminal", "system", "displays", "follow"]
        onExited: code => {
            if (code !== 0 && root.wanted) retry.start();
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
