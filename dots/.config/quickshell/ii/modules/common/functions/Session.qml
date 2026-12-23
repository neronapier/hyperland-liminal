pragma Singleton
import Quickshell
import Quickshell.Io
import qs.services
import qs.modules.common

Singleton {
    id: root

    function closeAllWindows() {
        HyprlandData.windowList.map(w => w.pid).forEach(pid => {
            Quickshell.execDetached(["kill", pid]);
        });
    }

    function changePassword() {
        Quickshell.execDetached(["bash", "-c", `${Config.options.apps.changePassword}`]);
    }

    function lock() {
        Quickshell.execDetached(["loginctl", "lock-session"]);
    }

    // Closing the windows comes after the check: if programs are being installed, nothing happens except the notice.
    function unlessInstalling(command, closing) {
        guardProc.command = ["liminal", "apps", "guard"];
        guardProc.next = command;
        guardProc.closing = closing;
        guardProc.running = true;
    }

    Process {
        id: guardProc
        property string next
        property bool closing
        onExited: exitCode => {
            if (exitCode === 1)
                return;
            if (closing)
                root.closeAllWindows();
            Quickshell.execDetached(["bash", "-c", next]);
        }
    }

    function suspend() {
        root.unlessInstalling("systemctl suspend || loginctl suspend", false);
    }

    function logout() {
        closeAllWindows();
        // These two crash if the compositor goes away before them
        Quickshell.execDetached(["bash", "-c", "pkill -x hyprsunset; timeout 1 systemctl --user stop xdg-desktop-portal-hyprland; timeout 0.5 pidwait -x hyprsunset; pkill -i Hyprland"]);
    }

    function launchTaskManager() {
        Quickshell.execDetached(["bash", "-c", `${Config.options.apps.taskManager}`]);
    }

    function hibernate() {
        root.unlessInstalling("systemctl hibernate || loginctl hibernate", false);
    }

    // Without --no-wall the notice for other terminals is what is seen on screen when the session closes.
    function poweroff() {
        root.unlessInstalling("systemctl poweroff --no-wall || loginctl poweroff", true);
    }

    function reboot() {
        root.unlessInstalling("systemctl reboot --no-wall || loginctl reboot", true);
    }

    function rebootToFirmware() {
        root.unlessInstalling("systemctl reboot --firmware-setup --no-wall || loginctl reboot --firmware-setup", true);
    }
}
