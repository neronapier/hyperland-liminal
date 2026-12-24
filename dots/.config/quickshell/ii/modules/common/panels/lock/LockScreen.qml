pragma ComponentBehavior: Bound
import qs.modules.common.widgets
import qs
import qs.services
import qs.modules.common
import qs.modules.common.functions
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Hyprland

Scope {
    id: root

    required property Component lockSurface
    property alias context: lockContext
    property Component sessionLockSurface: WlSessionLockSurface {
        id: sessionLockSurface
        LayoutMirror {}
        color: "transparent"
        // The compositor shows the session through this surface so that the background can be seen.
        // Until the background covers the windows, this has to hide them.
        Rectangle {
            anchors.fill: parent
            color: ColorUtils.transparentize(Appearance.colors.colLayer0Base, 0)
            visible: !GlobalStates.lockBackdrops[sessionLockSurface.screen?.name ?? ""]

            // So small that it looks blurred, like the background that will replace it
            LockPicture {
                anchors.fill: parent
                scale: Config.options.lock.blur.extraZoom
            }
            Rectangle {
                anchors.fill: parent
                color: ColorUtils.transparentize(Appearance.colors.colLayer0, 0.7)
            }
        }
        Loader {
            active: GlobalStates.screenLocked
            anchors.fill: parent
            opacity: active ? 1 : 0
            Behavior on opacity {
                animation: Appearance.animation.elementMoveFast.colorAnimation.createObject(this)
            }
            sourceComponent: root.lockSurface
        }
    }

    component LockPicture: Image {
        source: GlobalStates.lockPicture
        sourceSize.width: 48
        fillMode: Image.PreserveAspectCrop
        smooth: true
        asynchronous: true
    }
    // Keeps it loaded: the one of the lock then appears in its first frame
    LockPicture {}

    Process {
        id: unlockKeyringProc
        onExited: (exitCode, exitStatus) => {
            KeyringStorage.fetchKeyringData();
        }
    }
    function unlockKeyring() {
        unlockKeyringProc.exec({
            environment: ({
                "UNLOCK_PASSWORD": lockContext.currentText
            }),
            command: ["liminal", "keyring", "unlock"]
        })
    }

    // This stores all the information shared between the lock surfaces on each screen.
    // https://github.com/quickshell-mirror/quickshell-examples/tree/master/lockscreen
    LockContext {
        id: lockContext

        Connections {
            target: GlobalStates
            function onScreenLockedChanged() {
                if (GlobalStates.screenLocked) {
                    lockContext.reset();
                    lockContext.tryFingerUnlock();
                }
            }
        }

        onUnlocked: (targetAction) => {
            // Perform the target action if it's not just unlocking
            if (targetAction == LockContext.ActionEnum.Poweroff) {
                Session.poweroff();
                return;
            } else if (targetAction == LockContext.ActionEnum.Reboot) {
                Session.reboot();
                return;
            }

            // Unlock the keyring if configured to do so
            if (Config.options.lock.security.unlockKeyring) root.unlockKeyring(); // Async

            // Unlock the screen before exiting, or the compositor will display a
            // fallback lock you can't interact with.
            GlobalStates.screenLocked = false;

            // Reset
            lockContext.reset();

            // Post-unlock actions
            if (lockContext.alsoInhibitIdle) {
                lockContext.alsoInhibitIdle = false;
                Idle.toggleInhibit(true);
            }
        }
    }

    WlSessionLock {
        id: lock
        locked: GlobalStates.screenLocked
        surface: root.sessionLockSurface
    }

    function lock() {
        if (Config.options.lock.useHyprlock) {
            Quickshell.execDetached(["liminal", "once", "hyprlock"]);
            return;
        }
        GlobalStates.screenLocked = true;
    }

    IpcHandler {
        target: "lock"

        function activate(): void {
            root.lock();
        }
        function focus(): void {
            lockContext.shouldReFocus();
        }
    }

    GlobalShortcut {
        name: "lock"
        description: "Locks the screen"

        onPressed: {
            root.lock()
        }
    }

    GlobalShortcut {
        name: "lockFocus"
        description: "Re-focuses the lock screen. This is because Hyprland after waking up for whatever reason"
            + "decides to keyboard-unfocus the lock screen"

        onPressed: {
            lockContext.shouldReFocus();
        }
    }

    GlobalShortcut {
        name: "unlock"
        description: "Unlocks the screen when logind says so: coming back from the login screen, the password has just been typed"

        onPressed: {
            GlobalStates.screenLocked = false;
            lockContext.reset();
        }
    }

    // Reading its files again throws away the lock, and the compositor does not accept another one from the same program.
    Binding {
        target: Quickshell
        property: "watchFiles"
        value: !GlobalStates.screenLocked
    }

    // The interface may have closed with the screen locked: the compositor keeps it locked, with nobody
    // to ask for the password.
    Process {
        id: lockedBefore
        command: ["liminal", "lock", "orphan"]
        onExited: code => {
            if (code === 0) root.lock();
        }
    }
    function initIfReady() {
        if (!Config.ready || !Persistent.ready) return;
        lockedBefore.running = true;
        if (Config.options.lock.launchOnStartup && Persistent.isNewHyprlandInstance) {
            root.lock();
        } else {
            KeyringStorage.fetchIfUnlocked();
        }
    }
    Connections {
        target: Config
        function onReadyChanged() {
            root.initIfReady();
        }
    }
    Connections {
        target: Persistent
        function onReadyChanged() {
            root.initIfReady();
        }
    }
}
