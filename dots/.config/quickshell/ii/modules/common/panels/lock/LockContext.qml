import qs
import qs.modules.common
import qs.services
import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Services.Pam

Scope {
    id: root

    enum ActionEnum { Unlock, Poweroff, Reboot }

    signal shouldReFocus()
    signal unlocked(targetAction: var)
    signal failed()

    // These properties are in the context and not individual lock surfaces
    // so all surfaces can share the same state.
    property string currentText: ""
    property bool unlockInProgress: false
    property bool showFailure: false
    // pam_faillock blocks the account for a while after several failures, even with the right password
    property int minutesBlocked: 0
    readonly property string failureText: root.minutesBlocked > 0 ? Translation.tr("Account locked for %1 min").arg(root.minutesBlocked) : Translation.tr("Incorrect password")
    property bool fingerprintsConfigured: false
    property var targetAction: LockContext.ActionEnum.Unlock
    property bool alsoInhibitIdle: false

    function resetTargetAction() {
        root.targetAction = LockContext.ActionEnum.Unlock;
    }

    function clearText() {
        root.currentText = "";
    }

    function resetClearTimer() {
        passwordClearTimer.restart();
    }

    function reset() {
        root.resetTargetAction();
        root.clearText();
        root.unlockInProgress = false;
        stopFingerPam();
    }

    Timer {
        id: passwordClearTimer
        interval: 10000
        onTriggered: {
            root.reset();
            if (GlobalStates.screenLocked) root.tryFingerUnlock();
        }
    }

    onCurrentTextChanged: {
        if (currentText.length > 0) {
            showFailure = false;
            GlobalStates.screenUnlockFailed = false;
        }
        GlobalStates.screenLockContainsCharacters = currentText.length > 0;
        passwordClearTimer.restart();
    }

    function tryUnlock(alsoInhibitIdle = false) {
        root.alsoInhibitIdle = alsoInhibitIdle;
        root.unlockInProgress = true;
        root.minutesBlocked = 0;
        pam.start();
    }

    // Each time: a finger may have been added or forgotten since the last one.
    function tryFingerUnlock() {
        fingerRetry.stop();
        if (!fingerprintCheckProc.running) fingerprintCheckProc.running = true;
    }

    function stopFingerPam() {
        if (fingerPam.active) {
            fingerPam.abort();
        }
    }

    Process {
        id: fingerprintCheckProc
        command: ["liminal", "system", "fingerprint"]
        stdout: StdioCollector { id: fingerprintOutputCollector }
        onExited: exitCode => {
            let fingers = [];
            try {
                if (exitCode === 0) fingers = JSON.parse(fingerprintOutputCollector.text).fingers;
            } catch (e) {}
            root.fingerprintsConfigured = fingers.length > 0;
            if (root.fingerprintsConfigured && GlobalStates.screenLocked && !fingerPam.active) fingerPam.start();
        }
    }
    // Not at once: with the reader unplugged it would be asking without rest.
    Timer {
        id: fingerRetry
        interval: 1000
        onTriggered: if (GlobalStates.screenLocked) root.tryFingerUnlock()
    }

    PamContext {
        id: pam

        // pam_unix will ask for a response for the password prompt
        onPamMessage: {
            if (this.responseRequired) {
                this.respond(root.currentText);
            } else {
                // «(9 minutes left to unlock)», in any language
                const minutes = /^\(\D*(\d+)[^)]*\)$/.exec(this.message.trim());
                if (minutes) root.minutesBlocked = parseInt(minutes[1]);
            }
        }

        // pam_unix won't send any important messages so all we need is the completion status.
        onCompleted: result => {
            if (result == PamResult.Success) {
                root.unlocked(root.targetAction);
                stopFingerPam();
            } else {
                root.clearText();
                root.unlockInProgress = false;
                GlobalStates.screenUnlockFailed = true;
                root.showFailure = true;
            }
        }
    }

    PamContext {
        id: fingerPam

        configDirectory: "pam"
        config: "fprintd.conf"

        onCompleted: result => {
            if (result == PamResult.Success) {
                root.unlocked(root.targetAction);
                stopFingerPam();
            } else if (result == PamResult.Error) { // if timeout or etc..
                fingerRetry.restart();
            }
        }
    }
}
