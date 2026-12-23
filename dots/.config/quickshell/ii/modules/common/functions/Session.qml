pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import qs.modules.common

/** The closing of windows, and the notice if programs are being installed, are in `liminal session`. */
Singleton {
    id: root

    function changePassword() {
        UserOrder.run(Config.options.apps.changePassword);
    }

    function launchTaskManager() {
        UserOrder.run(Config.options.apps.taskManager);
    }

    function lock() {
        Quickshell.execDetached(["loginctl", "lock-session"]);
    }

    /** Goes to the screen where one enters; this session stays open, and locked. */
    function switchUser() {
        Quickshell.execDetached(["liminal", "session", "switch"]);
    }

    function suspend() {
        Quickshell.execDetached(["liminal", "session", "suspend"]);
    }

    function hibernate() {
        Quickshell.execDetached(["liminal", "session", "hibernate"]);
    }

    /** Only true if afterwards it would be possible to come back: there is space in the disk and the kernel is the same. */
    property bool canHibernate: false
    function refresh() {
        hibernateProc.running = true;
    }
    Component.onCompleted: refresh()
    Process {
        id: hibernateProc
        command: ["liminal", "system", "power", "hibernate", "--check"]
        onExited: exitCode => root.canHibernate = exitCode === 0
    }

    function logout() {
        Quickshell.execDetached(["liminal", "session", "logout"]);
    }

    function poweroff() {
        Quickshell.execDetached(["liminal", "session", "poweroff"]);
    }

    function reboot() {
        Quickshell.execDetached(["liminal", "session", "reboot"]);
    }

    function rebootToFirmware() {
        Quickshell.execDetached(["liminal", "session", "firmware"]);
    }
}
