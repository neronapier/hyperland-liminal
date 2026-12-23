pragma Singleton
import Quickshell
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
