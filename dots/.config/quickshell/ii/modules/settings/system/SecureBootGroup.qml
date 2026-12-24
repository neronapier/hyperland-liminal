import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** Secure Boot: how it is and, one step after another, how to turn it on. */
SettingGroup {
    id: root
    /** Some disk is encrypted by Windows, which asks for its key when this changes. */
    property bool bitlocker: false
    readonly property var info: status.result
    readonly property string firmware: root.info?.firmware ?? ""
    readonly property bool active: root.info?.active ?? false
    readonly property bool enrolled: root.info?.enrolled ?? false
    readonly property bool on: root.firmware === "on"
    readonly property bool done: root.on && root.active && root.enrolled
    readonly property bool broken: root.active && (root.info?.problem ?? null) !== null
    readonly property bool guided: (root.info?.supported ?? false) && root.firmware !== "none" && !root.done && (!root.on || root.active)
    readonly property bool working: change.busy || job.busy
    /** The step to do now: sign, let the board accept keys, save them, restart. */
    readonly property int step: !root.active ? 1 : root.enrolled ? 4 : root.firmware === "setup" ? 3 : 2

    readonly property var reasons: ({
        "unsupported": Translation.tr("This computer does not have Secure Boot, or it starts in the old way (BIOS)."),
        "elsewhere": Translation.tr("Restart first: an earlier copy of the system is in use."),
        "busy": Translation.tr("Programs are being installed or removed. Wait for it to end and try again."),
        "loader": Translation.tr("The boot menu of this computer is not one of those that Liminal OS installs."),
        "sbctl": Translation.tr("The program that signs is missing. Try again to install it."),
        "kernel": Translation.tr("The installed kernel is not complete. Update the system first."),
        "prepare": Translation.tr("The startup has yet to be signed."),
        "setup": Translation.tr("The board does not accept new keys yet: the previous step is missing."),
        "firmware": Translation.tr("The board has not kept the keys. Look for an update of its firmware, or leave Secure Boot off."),
        "on": Translation.tr("Turn off Secure Boot in the settings of the board first.")
    })

    function look() {
        status.ask(["liminal", "system", "secure-boot"]);
    }
    function ask(what: string) {
        change.error = "";
        change.ask(["liminal", "system", "secure-boot", "change", what], "", () => root.look());
    }
    function sign() {
        change.error = "";
        if (root.info?.tool) root.ask("prepare");
        else job.install(["sbctl"], false);
    }

    section: "secure-boot"
    visible: root.info !== null
    title: Translation.tr("Secure Boot")
    description: Translation.tr("The board only starts what is signed. Here it is signed with keys that are created in this computer and never leave it.")

    Component.onCompleted: root.look()
    SystemCommand { id: status }
    SystemCommand {
        id: change
        onFailed: root.look()
    }
    PackageJob {
        id: job
        onDone: root.ask("prepare")
    }

    SettingRow {
        id: state
        icon: root.done && !root.broken ? "verified_user" : root.on ? "shield" : "gpp_maybe"
        title: root.firmware === "none" ? Translation.tr("Not compatible") : root.on ? Translation.tr("On")
            : root.firmware === "setup" ? Translation.tr("Off, in setup mode") : Translation.tr("Off")
        subtitle: root.firmware === "none" ? root.reasons.unsupported
            : root.done ? Translation.tr("This computer starts with its own keys, and each update is signed by itself")
            : root.on ? Translation.tr("With keys that are not those of this computer")
            : root.firmware === "setup" ? Translation.tr("The board is waiting for new keys")
            : !root.info?.supported ? root.reasons.loader : Translation.tr("The board starts any system, also one that someone has changed")
        SettingButton {
            visible: root.done
            enabled: !root.working
            buttonText: Translation.tr("Turn off Secure Boot…")
            onClicked: ending.open()
        }
    }

    SettingNotice {
        Layout.margins: 8
        error: !change.denied
        icon: change.denied ? "lock" : "error"
        text: change.error.length === 0 ? "" : root.reasons[change.error.toLowerCase()] ?? change.error
        SettingButton {
            symbol: "close"
            tip: Translation.tr("Close")
            onClicked: change.error = ""
        }
    }
    SettingNotice {
        Layout.margins: 8
        error: root.broken
        icon: "gpp_maybe"
        text: root.broken ? Translation.tr("Part of the startup is not signed and the computer might not start. Sign it before restarting.")
            : root.active && (root.info?.changed ?? 0) > 0 ? Translation.tr("Something of the startup changed while the computer was off. If it was not you, someone may have had the computer. “Sign again” makes it from the installed system.") : ""
        SettingButton {
            enabled: visible && !root.working
            primary: true
            buttonText: change.busy ? Translation.tr("Signing…") : Translation.tr("Sign again")
            onClicked: root.sign()
        }
    }

    // Until it is on, what is missing
    Step {
        number: 1
        title: Translation.tr("Create the keys and sign the startup")
        subtitle: root.info?.tool ? Translation.tr("Nothing changes yet: the computer goes on starting as before")
            : Translation.tr("A small program (sbctl) is installed. Nothing changes yet: the computer goes on starting as before")
        SettingButton {
            enabled: visible && !root.working
            primary: true
            buttonText: change.busy ? Translation.tr("Signing…") : Translation.tr("Create and sign")
            onClicked: root.sign()
        }
    }
    PackageProgress { job: job }
    Step {
        number: 2
        title: Translation.tr("Let the board accept new keys")
        subtitle: Translation.tr("In its settings, under “Secure Boot”, choose “Setup Mode”, “Clear keys” or “Reset to Setup Mode”. Save and come back here.")
        SettingButton {
            enabled: visible && !root.working
            primary: true
            buttonText: Translation.tr("Open its settings…")
            onClicked: entering.open()
        }
    }
    Step {
        number: 3
        title: Translation.tr("Save the keys in the board")
        subtitle: Translation.tr("Those of Microsoft are saved too: some graphics cards need them to show an image")
        SettingButton {
            enabled: visible && !root.working && !root.broken
            primary: true
            buttonText: change.busy ? Translation.tr("Saving…") : Translation.tr("Save the keys")
            onClicked: root.ask("enroll")
        }
    }
    Step {
        number: 4
        title: Translation.tr("Restart")
        subtitle: Translation.tr("Most boards turn it on by themselves. If it is still off afterwards, turn on “Secure Boot” in the settings of the board.")
        SettingButton {
            enabled: visible && !root.working
            buttonText: Translation.tr("Open its settings…")
            onClicked: entering.open()
        }
        SettingButton {
            enabled: visible && !root.working && !root.broken
            primary: true
            buttonText: Translation.tr("Restart…")
            onClicked: restarting.open()
        }
    }

    SettingRow {
        visible: root.active && !root.on
        icon: "undo"
        title: Translation.tr("Stop signing")
        subtitle: Translation.tr("The startup goes back to how it was")
        SettingButton {
            enabled: !root.working
            buttonText: Translation.tr("Stop signing…")
            onClicked: ending.open()
        }
    }
    SettingRow {
        visible: root.guided || root.done
        icon: root.info?.encrypted ? "lock" : "lock_open"
        title: root.info?.encrypted ? Translation.tr("The disk is encrypted") : Translation.tr("The disk is not encrypted")
        subtitle: root.info?.encrypted ? Translation.tr("Together they protect the computer also if someone has it in their hands")
            : Translation.tr("Whoever takes the disk out can read it and copy these keys. Secure Boot alone does not prevent it: that takes encryption, which is chosen when installing.")
    }
    SettingRow {
        visible: (root.info?.quirks ?? 0) > 0 && (root.guided || root.done)
        icon: "developer_board"
        title: Translation.tr("This board is known for not checking everything")
        subtitle: Translation.tr("As it comes, it also starts what is not signed. In its settings, look for “Image Execution Policy” and choose “Deny Execute”.")
    }

    component Step: SettingRow {
        required property int number
        visible: root.guided
        icon: root.step > number ? "check_circle" : root.step === number ? `counter_${number}` : "radio_button_unchecked"
        // Hidden, its button would keep the keyboard.
        opacity: root.step === number ? 1 : 0.8
        Accessible.name: root.step > number ? Translation.tr("%1: done").arg(title) : title
        Component.onCompleted: {
            for (const button of controls) button.visible = Qt.binding(() => root.step === number);
        }
    }
    component Fact: RowLayout {
        property alias symbol: symbolItem.text
        property alias text: textItem.text
        Layout.fillWidth: true
        spacing: 10
        MaterialSymbol {
            id: symbolItem
            Layout.alignment: Qt.AlignTop
            iconSize: 20
            color: Appearance.colors.colOnSurfaceVariant
        }
        StyledText {
            id: textItem
            Layout.fillWidth: true
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurface
        }
    }

    SettingDialog {
        id: entering
        dialogWidth: 520
        title: Translation.tr("Open the settings of the board?")
        description: Translation.tr("The computer restarts and shows them. Save what you have open first.")
        acceptText: Translation.tr("Restart")
        onAccepted: {
            entering.close();
            leaving.ask(["liminal", "session", "firmware"]);
        }
        Fact {
            symbol: "search"
            text: root.step === 4 ? Translation.tr("Look for “Secure Boot”, usually under “Security” or “Boot”, and turn it on.")
                : Translation.tr("Look for “Secure Boot”, usually under “Security” or “Boot”. Its option may be called “Setup Mode”, “Clear Secure Boot keys” or “Delete all keys”.")
        }
        Fact {
            symbol: "photo_camera"
            text: Translation.tr("Take a photo of that screen with your phone before changing anything.")
        }
        Fact {
            symbol: "keyboard"
            text: Translation.tr("If they do not appear, turn on the computer while pressing Del, F2 or F10.")
        }
        Fact {
            visible: root.bitlocker
            symbol: "key"
            text: Translation.tr("This computer has a disk encrypted by Windows (BitLocker). Afterwards, Windows may ask for its recovery key: have it at hand before continuing. It is in your Microsoft account, in aka.ms/myrecoverykey.")
        }
    }
    SettingDialog {
        id: restarting
        title: Translation.tr("Restart now?")
        description: Translation.tr("Save what you have open first")
        acceptText: Translation.tr("Restart")
        onAccepted: {
            restarting.close();
            leaving.ask(["liminal", "session", "reboot"]);
        }
        Fact {
            symbol: "help"
            text: Translation.tr("If it did not start, turn off “Secure Boot” in the settings of the board: everything goes on working without it.")
        }
    }
    SettingDialog {
        id: ending
        dialogWidth: 520
        title: root.on ? Translation.tr("Turn off Secure Boot") : Translation.tr("Stop signing the startup?")
        description: root.on ? Translation.tr("It is turned off in the settings of the board, under “Secure Boot”. Afterwards you can stop signing from here, or leave it as it is: the computer starts the same.")
            : Translation.tr("The startup goes back to how it was. Do not turn on Secure Boot in the board afterwards, or the computer will not start.")
        acceptText: root.on ? Translation.tr("Restart and open them") : Translation.tr("Stop signing")
        onAccepted: {
            ending.close();
            if (root.on) leaving.ask(["liminal", "session", "firmware"]);
            else root.ask("off");
        }
    }
    SystemCommand {
        id: leaving
        // A notice has already said why.
        onFailed: root.look()
    }
}
