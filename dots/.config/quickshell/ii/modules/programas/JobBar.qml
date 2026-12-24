pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import qs.modules.settings.system
import qs.services

/** The operation in progress and, when it ends, how it went. It is there in every page. */
Rectangle {
    id: root
    readonly property var job: Programs.job
    readonly property var outcome: Programs.outcome
    readonly property bool failed: root.outcome !== null && !root.outcome.ok
    readonly property var entry: root.outcome?.ok && root.outcome.kind === "install" && root.program?.desktop && DesktopEntries.applications.values.length > 0
        ? DesktopEntries.byId(root.program.desktop.replace(/\.desktop$/, "")) : null
    /** The page of the program just installed, to open it. */
    property var program: null

    signal restoreAsked(string copy)
    signal updateAndInstallAsked(var packages)

    readonly property string title: {
        const j = root.job ?? root.outcome;
        if (!j) return "";
        const what = Programs.titleOf(j.packages ?? []);
        if (root.job) return ({
            install: Translation.tr("Installing %1"), remove: Translation.tr("Removing %1"), update: j.flathub ? Translation.tr("Updating the programs from Flathub") : Translation.tr("Updating the system"),
            repair: Translation.tr("Repairing the system"), restore: Translation.tr("Going back to an earlier copy"), forget: Translation.tr("Deleting a copy")
        }[j.kind] ?? "").replace("%1", what);
        if (j.ok) return j.nothing ? Translation.tr("There was nothing to change") : ({
            install: Translation.tr("%1 is installed"), remove: Translation.tr("%1 has been removed"), update: j.ofFlathub ? Translation.tr("The programs from Flathub are up to date") : Translation.tr("The system is up to date"),
            repair: Translation.tr("The system is repaired"), restore: Translation.tr("The earlier copy is ready"), forget: Translation.tr("The copy has been deleted")
        }[j.kind] ?? "").replace("%1", what);
        return ({
            install: Translation.tr("%1 could not be installed"), remove: Translation.tr("%1 could not be removed"), update: j.ofFlathub ? Translation.tr("The programs from Flathub could not be updated") : Translation.tr("The system could not be updated"),
            repair: Translation.tr("The system could not be repaired"), restore: Translation.tr("It was not possible to go back"), forget: Translation.tr("The copy could not be deleted")
        }[j.kind] ?? Translation.tr("Something went wrong")).replace("%1", what);
    }

    readonly property string detail: {
        const j = root.job;
        if (j) switch (j.cancelling ? "cancelling" : j.stage) {
            case "permission": return Translation.tr("Waiting for permission");
            case "cancelling": return Translation.tr("Cancelling…");
            case "waiting": return Translation.tr("Waiting for another program to finish: %1").replace("%1", j.who);
            case "resolve": return Translation.tr("Preparing…");
            case "download": return j.total > 0 ? Translation.tr("Downloading: %1 of %2").replace("%1", Programs.size(j.done)).replace("%2", Programs.size(j.total)) : Translation.tr("Downloading…");
            case "flathub": return j.of > 1 ? Translation.tr("Downloading and installing: part %1 of %2").replace("%1", j.n).replace("%2", j.of) : Translation.tr("Downloading and installing…");
            case "copy": return Translation.tr("Keeping a copy of the system…");
            case "install": case "remove":
                return j.item ? Translation.tr("%1 (%2 of %3)").replace("%1", Programs.nameOf(j.item)).replace("%2", j.n).replace("%3", j.of) : Translation.tr("Applying the changes…");
            case "restore": return Translation.tr("Preparing the copy…");
            default: return Translation.tr("Finishing…");
        }
        const o = root.outcome;
        if (!o) return "";
        if (o.ok) {
            if (o.flathub) return Translation.tr("The programs from Flathub could not be updated. You can try again later.");
            if (o.kind === "restore") return o.kept === false ? Translation.tr("Restart to use it.") : Translation.tr("Restart to use it. What you had is kept as another copy.");
            if ((o.reboot ?? []).length > 0) return o.reboot.includes("kernel") ? Translation.tr("Restart when you can: the kernel has changed.")
                : o.reboot.includes("driver") ? Translation.tr("Restart when you can: the graphics driver has changed.") : Translation.tr("Restart when you can: basic parts of the system have changed.");
            if (o.ours === "refused") return Translation.tr("The updates of Liminal OS were left out: their signature is not valid.");
            if (o.session) return Translation.tr("Umbra has been updated too. Log out and back in to start using the new interface.");
            if (o.hooks) return Translation.tr("Something could not be configured at the end. If you notice anything strange, go back to the earlier copy.");
            return "";
        }
        const spaces = String(o.error).split(" ").map(Number);
        const bootSpace = Number(String(o.error).match(/^\/boot: (\d+)$/)?.[1] ?? 0);
        if (o.ofFlathub && o.code === "network") return Translation.tr("The connection was lost or Flathub does not answer. Nothing has changed.");
        if (o.ofFlathub && o.code === "missing") return Translation.tr("It is no longer in Flathub.");
        if (o.ofFlathub && o.code === "interrupted") return Translation.tr("It was cut halfway. Try again.");
        if (o.ofFlathub && ["flatpak", "signature"].includes(o.code)) return Translation.tr("Flathub sent something that could not be installed. Nothing has changed.");
        return ({
            running: Translation.tr("There is another operation in progress. Try again when it ends."),
            denied: Translation.tr("Permission could not be asked for."),
            network: Translation.tr("The connection was lost or the servers do not answer. Nothing has changed; what was already downloaded is kept."),
            space: spaces.length === 2 && spaces.every(n => n >= 0) ? Translation.tr("There is not enough space: it needs %1 and there are %2 free. Nothing has changed.").replace("%1", Programs.size(spaces[0])).replace("%2", Programs.size(spaces[1]))
                : Translation.tr("There is not enough space on the disk. Nothing has changed."),
            "boot-space": bootSpace > 0 ? Translation.tr("There is not enough space in the startup partition to keep the current kernel while it changes: free %1 in /boot. Nothing has changed.").replace("%1", Programs.size(bootSpace))
                : Translation.tr("There is not enough space in the startup partition. Nothing has changed."),
            conflict: Translation.tr("It is not compatible with something that is installed. Nothing has changed."),
            dependencies: Translation.tr("Something that is installed needs a version that would no longer be there. Nothing has changed."),
            files: Translation.tr("There are files in the way that belong to no program. Nothing has changed."),
            missing: Translation.tr("It is no longer in the repositories."),
            stale: Translation.tr("The system has to be updated first."),
            signature: Translation.tr("The signature of a package is not valid, so it has not been installed. Try again later."),
            vital: Translation.tr("The system needs it."),
            copy: Translation.tr("The copy to go back could not be made, so nothing has changed."),
            elsewhere: Translation.tr("Restart first: an earlier copy of the system is in use."),
            boot: Translation.tr("The new kernel cannot start. Go back to the earlier copy before turning the computer off."),
            unsigned: Translation.tr("It has been installed, but part of the startup is not signed. Before restarting, go to Settings › Firmware › Secure Boot and press “Sign again”."),
            interrupted: Translation.tr("It was cut halfway. Finish it or go back to the earlier copy before turning the computer off.")
        })[o.code] ?? String(o.error).split("\n")[0];
    }
    // The answer of pacman, when there is no better explanation
    readonly property string log: root.failed && ["conflict", "dependencies", "files", "pacman", "flatpak", "signature"].includes(root.outcome.code) ? String(root.outcome.error) : ""
    property bool logShown: false
    onOutcomeChanged: logShown = false

    visible: root.job !== null || root.outcome !== null
    implicitHeight: visible ? column.implicitHeight + 28 : 0
    radius: Appearance.rounding.normal
    color: root.failed ? Appearance.colors.colErrorContainer : Appearance.colors.colSecondaryContainer
    readonly property color colText: root.failed ? Appearance.colors.colOnErrorContainer : Appearance.colors.colOnSecondaryContainer
    Accessible.role: Accessible.AlertMessage
    Accessible.name: `${root.title}. ${root.detail}`

    ColumnLayout {
        id: column
        anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 18; rightMargin: 12 }
        spacing: 10

        RowLayout {
            Layout.fillWidth: true
            spacing: 14
            MaterialSymbol {
                text: root.failed ? "error" : root.outcome ? "check_circle"
                    : ({ install: "download", remove: "delete", update: "upgrade", repair: "build", restore: "history", forget: "delete" })[root.job?.kind] ?? "sync"
                fill: root.outcome ? 1 : 0
                iconSize: 26
                color: root.colText
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 1
                StyledText {
                    Layout.fillWidth: true
                    text: root.title
                    textFormat: Text.PlainText
                    font.weight: Font.DemiBold
                    color: root.colText
                    elide: Text.ElideRight
                }
                StyledText {
                    Layout.fillWidth: true
                    visible: text.length > 0
                    text: root.detail
                    textFormat: Text.PlainText
                    wrapMode: root.job ? Text.NoWrap : Text.Wrap
                    elide: Text.ElideRight
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    color: root.colText
                }
            }

            StyledText {
                visible: root.job !== null && root.job.percent > 0
                text: `${Math.floor(root.job?.percent ?? 0)} %`
                font.weight: Font.Medium
                color: root.colText
            }
            BarButton {
                visible: root.job?.cancellable ?? false
                buttonText: Translation.tr("Cancel")
                onClicked: Programs.cancel()
            }
            BarButton {
                visible: root.log.length > 0
                buttonText: root.logShown ? Translation.tr("Hide details") : Translation.tr("Details")
                onClicked: root.logShown = !root.logShown
            }
            BarButton {
                visible: root.failed && root.outcome.code === "stale" && root.outcome.kind === "install"
                buttonText: Translation.tr("Update and install")
                onClicked: root.updateAndInstallAsked(root.outcome.packages)
            }
            BarButton {
                visible: root.failed && root.outcome.code === "interrupted" && !root.outcome.ofFlathub
                buttonText: Translation.tr("Finish it")
                onClicked: Programs.repair()
            }
            BarButton {
                visible: (root.failed || (root.outcome?.hooks ?? false)) && (root.outcome.copy ?? "").length > 0
                buttonText: Translation.tr("Go back")
                onClicked: root.restoreAsked(root.outcome.copy)
            }
            BarButton {
                visible: root.failed && ["network", "running", "denied"].includes(root.outcome.code) && root.outcome.kind === "update"
                buttonText: Translation.tr("Try again")
                onClicked: Programs.update()
            }
            BarButton {
                visible: root.entry !== null
                buttonText: Translation.tr("Open")
                onClicked: root.entry.execute()
            }
            BarButton {
                visible: root.outcome?.ok === true && (root.outcome.reboot ?? []).length > 0
                buttonText: Translation.tr("Restart")
                onClicked: Session.reboot()
            }
            BarButton {
                visible: root.outcome?.ok === true && root.outcome.session === true && (root.outcome.reboot ?? []).length === 0
                buttonText: Translation.tr("Log out")
                onClicked: Session.logout()
            }
            SettingButton {
                visible: root.outcome !== null
                symbol: "close"
                tip: Translation.tr("Close")
                colText: root.colText
                onClicked: Programs.outcome = null
            }
        }

        StyledProgressBar {
            visible: root.job !== null
            Layout.fillWidth: true
            Layout.rightMargin: 6
            valueBarHeight: 6
            trackColor: ColorUtils.transparentize(root.colText, 0.82)
            value: (root.job?.percent ?? 0) / 100
        }
        StyledText {
            // Said before anyone looks for the button that is no longer there
            visible: root.job !== null && !root.job.flathub && ["copy", "install", "remove", "restore", "finish"].includes(root.job.stage)
            Layout.fillWidth: true
            text: Translation.tr("It can no longer be cancelled: stopping now would leave the system half changed. Do not turn the computer off. You can close this window.")
            wrapMode: Text.Wrap
            font.pixelSize: Appearance.font.pixelSize.smallie
            color: root.colText
        }
        StyledText {
            visible: root.logShown && root.log.length > 0
            Layout.fillWidth: true
            Layout.rightMargin: 6
            text: root.log
            textFormat: Text.PlainText
            wrapMode: Text.WrapAnywhere
            maximumLineCount: 10
            elide: Text.ElideRight
            font.family: Appearance.font.family.monospace
            font.pixelSize: Appearance.font.pixelSize.smallie
            color: root.colText
        }
    }

    component BarButton: SettingButton {
        colBackground: ColorUtils.transparentize(root.colText, 0.88)
        colBackgroundHover: ColorUtils.transparentize(root.colText, 0.78)
        colText: root.colText
    }
}
