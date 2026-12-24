//@ pragma AppId liminal-setup
//@ pragma UseQApplication
//@ pragma Env QS_NO_RELOAD_POPUP=1
//@ pragma Env QT_QUICK_CONTROLS_STYLE=Basic
//@ pragma Env QT_QUICK_FLICKABLE_WHEEL_DECELERATION=10000

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import Quickshell
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.instalador

ApplicationWindow {
    id: root
    LayoutMirroring.enabled: Translation.rightToLeft
    LayoutMirroring.childrenInherit: true

    readonly property var steps: Setup.repairing ? [
        { name: Translation.tr("Welcome"), component: "WelcomePage" },
        { name: Translation.tr("System"), component: "RepairPage" },
        { name: Translation.tr("Diagnosis"), component: "DiagnosisPage" },
        { name: Translation.tr("Repair"), component: "InstallPage" },
        { name: Translation.tr("Finish"), component: "FinishPage" }
    ] : [
        { name: Translation.tr("Welcome"), component: "WelcomePage" },
        { name: Translation.tr("Location"), component: "LocationPage" },
        { name: Translation.tr("Keyboard"), component: "KeyboardPage" },
        { name: Translation.tr("Startup"), component: "BootPage" },
        { name: Translation.tr("Partitions"), component: "DiskPage" },
        { name: Translation.tr("Programs"), component: "PackagesPage" },
        { name: Translation.tr("User"), component: "UserPage" },
        { name: Translation.tr("Summary"), component: "SummaryPage" },
        { name: Translation.tr("Installation"), component: "InstallPage" },
        { name: Translation.tr("Finish"), component: "FinishPage" }
    ]
    property int step: 0
    readonly property string at: steps[step].component
    readonly property bool atInstall: at === "InstallPage"
    readonly property bool atEnd: at === "FinishPage"
    /** The last page before something is written. */
    readonly property bool atPlan: at === "SummaryPage" || at === "DiagnosisPage"
    /** The key of the disk goes before the end, and leaves the window when it has been kept. */
    readonly property bool atKey: atEnd && Setup.finished && Setup.recovery !== ""
    readonly property var page: loader.item
    property bool leaving: false

    visible: Translation.ready
    title: Setup.repairing ? Translation.tr("Repair Liminal OS") : Translation.tr("Install Liminal OS")
    width: 1100
    height: 690
    minimumWidth: 1000
    minimumHeight: 640
    color: Appearance.m3colors.m3background

    Component.onCompleted: {
        MaterialThemeLoader.reapplyTheme();
        Config.readWriteDelay = 0;
        Setup.load();
    }
    onClosing: close => {
        if (root.leaving || (root.atEnd && !root.atKey)) {
            Qt.quit();
            return;
        }
        close.accepted = false;
        root.askToLeave();
    }

    function askToLeave() {
        if (root.atKey)
            keyDialog.open();
        else if (root.atInstall)
            stopDialog.open();
        else if (root.step === 0 || Setup.repairing) // Nothing has been answered or changed
            Qt.quit();
        else
            leaveDialog.open();
    }
    function back() {
        if (!backButton.enabled || (root.page?.goBack?.() ?? false))
            return;
        root.step = root.at === "SummaryPage" && Setup.mode === "" ? 4 : root.step - 1; // The disk has to be chosen again
        if (root.step === 0 && Setup.repairing) {
            Setup.repairing = false;
            Repair.forget();
        }
    }
    function next() {
        if (!nextButton.enabled || (root.page?.goNext?.() ?? false))
            return;
        if (root.at === "SummaryPage")
            confirmDialog.open();
        else if (root.at === "DiagnosisPage")
            Repair.dangers.length > 0 ? dangerDialog.open() : root.repair();
        else
            root.step++;
    }

    function repair() {
        Repair.start();
        root.step++;
    }

    Connections {
        target: Setup
        function onInstallingChanged() {
            if (Setup.installing)
                return;
            stopDialog.close();
            if (Setup.finished)
                Repair.password = "";
            root.step = root.steps.length - 1;
        }
    }
    Connections {
        target: Repair
        function onLooked() {
            if (root.at === "RepairPage")
                root.step++;
        }
    }
    Connections {
        target: root.page
        ignoreUnknownSignals: true
        function onRepairAsked() {
            Setup.repairing = true;
            root.step = 1;
        }
    }

    Shortcut { sequence: "Alt+Left"; onActivated: root.back() }
    Shortcut { sequence: "Alt+Right"; onActivated: root.next() }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        Item { // Title bar
            Layout.fillWidth: true
            implicitHeight: 44
            DragHandler {
                target: null
                onActiveChanged: if (active) root.startSystemMove()
            }
            StyledText {
                anchors.centerIn: parent
                text: root.title
                color: Appearance.colors.colOnLayer0
            }
            RippleButton {
                id: closeButton
                anchors.right: parent.right
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                implicitWidth: 32
                implicitHeight: 32
                buttonRadius: Appearance.rounding.full
                focusPolicy: Qt.NoFocus
                Accessible.name: Translation.tr("Close")
                onClicked: root.close()
                contentItem: MaterialSymbol {
                    horizontalAlignment: Text.AlignHCenter
                    text: "close"
                    iconSize: 20
                    color: Appearance.colors.colOnLayer0
                }
            }
        }

        FocusScope {
            id: body
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            Layout.topMargin: 4
            focus: true
            // What the focused control does not use
            Keys.onReturnPressed: root.next()
            Keys.onEnterPressed: root.next()

            Connections { // The page has nothing to choose
                target: root.page
                ignoreUnknownSignals: true
                function onNothingToFocus() {
                    (nextButton.enabled ? nextButton : backButton).forceActiveFocus(Qt.TabFocusReason);
                }
            }
            Loader {
                id: loader
                anchors.fill: parent
                focus: true
                source: `modules/instalador/${root.atKey ? "RecoveryPage" : root.at}.qml`
                onLoaded: Qt.callLater(focusPage)
                function focusPage() {
                    if (item?.focusFirst)
                        item.focusFirst();
                    else if (nextButton.visible)
                        nextButton.forceActiveFocus(Qt.TabFocusReason);
                    else if (doneButton.visible)
                        doneButton.forceActiveFocus(Qt.TabFocusReason);
                }
            }
        }

        RowLayout { // Buttons
            Layout.fillWidth: true
            Layout.leftMargin: 28
            Layout.rightMargin: 28
            Layout.topMargin: 14
            Layout.bottomMargin: 14
            spacing: 8

            Hint {
                Layout.fillWidth: true
                kind: root.page?.hintKind ?? "info"
                text: root.page?.hint ?? ""
            }
            Item { Layout.fillWidth: true; visible: !(root.page?.hint) }
            ActionButton {
                id: backButton
                visible: !root.atInstall && !root.atEnd
                enabled: root.step > 0
                symbol: Translation.rightToLeft ? "chevron_right" : "chevron_left"
                buttonText: Translation.tr("Back")
                onClicked: root.back()
            }
            ActionButton {
                id: nextButton
                visible: !root.atInstall && !root.atEnd
                enabled: root.page?.canNext ?? false
                primary: true
                iconAtEnd: true
                symbol: root.atPlan ? (Setup.repairing ? "build" : "download") : Translation.rightToLeft ? "chevron_left" : "chevron_right"
                buttonText: root.atPlan ? (Setup.repairing ? Translation.tr("Repair") : Translation.tr("Install")) : Translation.tr("Next")
                onClicked: root.next()
            }
            ActionButton {
                visible: !root.atEnd
                Layout.leftMargin: 12
                enabled: !Setup.cancelling
                symbol: "close"
                buttonText: Setup.cancelling ? Translation.tr("Stopping…") : Translation.tr("Cancel")
                onClicked: root.askToLeave()
            }
            ActionButton {
                visible: root.atEnd && Setup.installError !== ""
                symbol: Translation.rightToLeft ? "chevron_right" : "chevron_left"
                buttonText: Setup.repairing ? Translation.tr("Look at it again") : Translation.tr("Back to the summary")
                onClicked: root.step = Setup.repairing ? 1 : root.steps.findIndex(s => s.component === "SummaryPage")
            }
            ActionButton {
                visible: root.atKey
                enabled: root.page?.ready ?? false
                primary: true
                iconAtEnd: true
                symbol: Translation.rightToLeft ? "chevron_left" : "chevron_right"
                buttonText: Translation.tr("Continue")
                onClicked: Setup.recovery = ""
            }
            ActionButton {
                id: doneButton
                visible: root.atEnd && !root.atKey
                primary: true
                symbol: root.page?.reboot ? "restart_alt" : Setup.installError ? "close" : "check"
                buttonText: root.page?.reboot ? Translation.tr("Restart") : Setup.installError ? Translation.tr("Close") : Translation.tr("Done")
                onClicked: {
                    if (root.page?.reboot)
                        Quickshell.execDetached(["systemctl", "reboot", "--no-wall"]);
                    Qt.quit();
                }
            }
        }

        Rectangle { // Steps
            Layout.fillWidth: true
            implicitHeight: 54
            color: Appearance.colors.colLayer1
            RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 18
                anchors.rightMargin: 12
                spacing: 2
                Logo {
                    Layout.rightMargin: 12
                    size: 28
                }
                Repeater {
                    model: root.steps
                    delegate: Rectangle {
                        id: stepItem
                        required property var modelData
                        required property int index
                        readonly property bool current: index === root.step
                        Layout.fillWidth: true
                        Layout.preferredWidth: 1
                        implicitHeight: 34
                        radius: Appearance.rounding.small
                        color: current ? Appearance.colors.colPrimary : "transparent"
                        StyledText {
                            anchors.centerIn: parent
                            width: Math.min(implicitWidth, parent.width - 4)
                            text: stepItem.modelData.name
                            elide: Text.ElideRight
                            font.pixelSize: Appearance.font.pixelSize.smallie
                            font.weight: stepItem.current ? Font.DemiBold : Font.Normal
                            color: stepItem.current ? Appearance.colors.colOnPrimary : stepItem.index < root.step ? Appearance.colors.colOnSurface : Appearance.colors.colOnSurfaceVariant
                        }
                    }
                }
            }
        }
    }

    SetupDialog {
        id: leaveDialog
        title: Translation.tr("Leave the installer?")
        icon: "logout"
        acceptText: Translation.tr("Leave")
        rejectText: Translation.tr("Stay")
        onAccepted: {
            root.leaving = true;
            root.close();
        }
        StyledText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
            text: Setup.tried ? Translation.tr("The installation did not finish, and the disk may have been left without a system that starts. You can open the installer again from the desktop with «Install Liminal OS».")
                : Translation.tr("Nothing on your disks has been changed. You can open it again from the desktop with «Install Liminal OS».")
        }
    }
    SetupDialog {
        id: keyDialog
        title: Translation.tr("Leave without keeping the key?")
        icon: "key"
        danger: true
        acceptText: Translation.tr("Leave")
        rejectText: Translation.tr("Go back")
        onAccepted: {
            root.leaving = true;
            root.close();
        }
        StyledText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
            text: Translation.tr("It will not be shown again. You can create another one later in Settings, Storage, with the password of the disk.")
        }
    }
    SetupDialog {
        id: stopDialog
        title: Setup.repairing ? Translation.tr("Stop the repair?") : Translation.tr("Stop the installation?")
        icon: "warning"
        danger: true
        acceptText: Translation.tr("Stop")
        rejectText: Setup.repairing ? Translation.tr("Keep repairing") : Translation.tr("Keep installing")
        onAccepted: Setup.cancelInstall()
        StyledText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
            text: Setup.repairing ? Translation.tr("The system may still not start until the repair is done again. Your files stay as they are.")
                : Translation.tr("The system will be left half installed and will not start. What has already been erased cannot be recovered.")
        }
    }
    SetupDialog {
        id: dangerDialog
        title: Translation.tr("Repair it anyway?")
        icon: "warning"
        danger: true
        acceptText: Translation.tr("Repair")
        rejectText: Translation.tr("Go back")
        onAccepted: root.repair()
        onClosed: if (Setup.installing) loader.focusPage()
        Repeater {
            model: Repair.dangers
            StyledText {
                required property var modelData
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                color: Appearance.colors.colOnSurfaceVariant
                text: modelData.text
            }
        }
    }
    SetupDialog {
        id: confirmDialog
        readonly property bool erases: Setup.mode !== "parallel" && (Setup.planned?.before ?? []).some(p => p.path && !(Setup.planned?.after ?? []).some(q => q.path === p.path && !q.new))
        title: Translation.tr("Install now?")
        icon: danger ? "warning" : "help"
        danger: erases || Setup.shrinksWindows
        acceptText: Translation.tr("Install now")
        rejectText: Translation.tr("Go back")
        onAccepted: {
            Setup.install();
            root.step++;
        }
        // Closing gives the focus back to a button that is no longer there
        onClosed: if (Setup.installing) loader.focusPage()
        StyledText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
            text: Translation.tr("The changes will be written to %1. Once it starts, they cannot be undone.").arg(Setup.disk ? Setup.diskName(Setup.disk) : "")
        }
        Hint {
            Layout.fillWidth: true
            kind: "danger"
            text: confirmDialog.erases ? (Setup.mode === "erase" ? Translation.tr("Everything on that disk will be erased.") : Translation.tr("What is on the partitions that are deleted or formatted will be erased.")) : Setup.shrinksWindows ? Translation.tr("If the power fails while Windows is being shrunk, it can be lost with all its files. Continue only if you have a copy.") : ""
        }
    }
}
