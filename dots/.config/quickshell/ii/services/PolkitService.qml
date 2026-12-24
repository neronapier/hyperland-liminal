pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Services.Polkit

Singleton {
    id: root
    property alias agent: polkitAgent
    property alias active: polkitAgent.isActive
    property alias flow: polkitAgent.flow
    property bool interactionAvailable: false
    // Changing who answers also ends the attempt as failed, with nothing typed.
    property bool submitted: false
    property bool wrong: false
    // The system does not bring most of these in other languages.
    readonly property var messages: ({
        "org.freedesktop.timedate1.set-ntp": Translation.tr("Change the automatic time"),
        "org.freedesktop.timedate1.set-time": Translation.tr("Change the date and time"),
        "org.freedesktop.timedate1.set-timezone": Translation.tr("Change the time zone"),
        "org.freedesktop.hostname1.set-static-hostname": Translation.tr("Change the name of the computer"),
        "org.freedesktop.hostname1.set-hostname": Translation.tr("Change the name of the computer"),
        "org.freedesktop.locale1.set-locale": Translation.tr("Change the language of the system"),
        "org.freedesktop.locale1.set-keyboard": Translation.tr("Change the keyboard of the login screen"),
        "org.freedesktop.accounts.user-administration": Translation.tr("Change the users of this computer"),
        "org.freedesktop.accounts.change-own-user-data": Translation.tr("Change your user"),
        "org.freedesktop.NetworkManager.settings.modify.system": Translation.tr("Change a network used by everyone"),
        "net.reactivated.fprint.device.enroll": Translation.tr("Change your fingerprints"),
        "org.fedoraproject.FirewallD1.config": Translation.tr("Change the firewall"),
        "org.fedoraproject.FirewallD1.all": Translation.tr("Change the firewall"),
        "org.freedesktop.fwupd.enable-remote": Translation.tr("Change the firmware settings"),
        "org.freedesktop.fwupd.modify-remote": Translation.tr("Change the firmware settings"),
    })
    readonly property var diskMessages: ({
        "mount": Translation.tr("Open the disk %1"),
        "unlock the encrypted device": Translation.tr("Unlock the encrypted disk %1"),
        "unmount": Translation.tr("Eject the disk %1"),
        "eject": Translation.tr("Eject the disk %1"),
        "power off the drive": Translation.tr("Eject the disk %1"),
        "modify the device": Translation.tr("Change the disk %1")
    })
    property string cleanMessage: {
        if (!root.flow) return "";
        const own = root.messages[root.flow.actionId];
        if (own) return own;
        const program = root.flow.message.match(/^Authentication is needed to run `(.+)' as the super user$/);
        if (program) return Translation.tr("Run “%1” as administrator").arg(program[1]);
        const disk = root.flow.message.match(/^Authentication is required to (mount|unlock the encrypted device|unmount|eject|power off the drive|modify the device) (.+?)( mounted by another user)?$/);
        if (disk) return root.diskMessages[disk[1]].arg(disk[2]);
        return root.flow.message.endsWith(".")
            ? root.flow.message.slice(0, -1)
            : root.flow.message
    }
    // Whoever does not manage the computer has to ask someone who does, and their own password is of no use.
    readonly property var other: flow?.selectedIdentity && flow.selectedIdentity.string !== Quickshell.env("USER") ? flow.selectedIdentity : null
    readonly property bool canChange: root.other !== null && (root.flow?.identities.length ?? 0) > 1
    property string cleanPrompt: {
        if (root.other) return Translation.tr("Password of %1").arg(root.other.displayName || root.other.string);
        const inputPrompt = PolkitService.flow?.inputPrompt.trim() ?? "";
        const cleanedInputPrompt = inputPrompt.endsWith(":") ? inputPrompt.slice(0, -1) : inputPrompt;
        const usePasswordChars = !PolkitService.flow?.responseVisible ?? true
        return (cleanedInputPrompt && Translation.tr(cleanedInputPrompt)) || (usePasswordChars ? Translation.tr("Password") : Translation.tr("Input"))
    }

    function nextIdentity() {
        root.wrong = false;
        const all = root.flow.identities;
        root.flow.selectedIdentity = all[(all.indexOf(root.flow.selectedIdentity) + 1) % all.length];
    }

    function cancel() {
        root.flow.cancelAuthenticationRequest()
        root.interactionAvailable = false
    }

    function submit(string) {
        root.submitted = true
        root.flow.submit(string)
        root.interactionAvailable = false
    }

    Connections {
        target: root.flow
        function onAuthenticationFailed() {
            root.wrong = root.submitted;
            root.submitted = false;
            root.interactionAvailable = true;
        }
    }

    PolkitAgent {
        id: polkitAgent
        onAuthenticationRequestStarted: {
            root.submitted = false;
            root.wrong = false;
            root.interactionAvailable = true;
        }
    }
}
