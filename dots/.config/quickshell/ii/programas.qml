//@ pragma UseQApplication
//@ pragma AppId liminal-programas
//@ pragma Env QS_NO_RELOAD_POPUP=1
//@ pragma Env QT_QUICK_CONTROLS_STYLE=Basic
//@ pragma Env QT_QUICK_FLICKABLE_WHEEL_DECELERATION=10000
//@ pragma Env QT_SCALE_FACTOR=1

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import Quickshell
import Quickshell.Io
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import qs.modules.programas
import qs.modules.settings.system

ApplicationWindow {
    id: root
    LayoutMirroring.enabled: Translation.rightToLeft
    LayoutMirroring.childrenInherit: true
    property real contentPadding: 8
    /** explore, installed, updates, copies or category/<name>. */
    property string page: "explore"
    /** The program whose page is open, above the current page. */
    property var program: null
    readonly property bool searching: sidebar.text.trim().length > 0
    readonly property bool compact: root.width < 900
    property bool sidebarOpen: false

    visible: Translation.ready
    onClosing: Qt.quit()
    title: Translation.tr("Programs")
    minimumWidth: 640
    minimumHeight: 480
    width: 1120
    height: 760
    color: Appearance.m3colors.m3background

    function open(page: string) {
        root.sidebarOpen = false;
        if (page.startsWith("package/")) {
            find.ask(["liminal", "apps", "show", "--", page.slice(8)], undefined, p => root.program = p);
            return;
        }
        root.program = null;
        sidebar.text = "";
        root.page = page.length > 0 ? page : "explore";
    }
    function show(program: var) {
        Programs.learn([program]);
        root.program = program;
    }
    function step(by: int) {
        const all = ["explore", "installed", "updates", "copies", ...Object.keys(Programs.categories).map(k => `category/${k}`)];
        root.open(all[(all.indexOf(root.page) + by + all.length) % all.length]);
    }
    function restore(id: string) {
        const copy = (Programs.status?.copies ?? []).find(c => c.id === id);
        if (copy) restoreDialog.ask(copy, false);
    }

    Component.onCompleted: {
        MaterialThemeLoader.reapplyTheme();
        root.open(Quickshell.env("LIMINAL_APPS_PAGE") ?? "");
        Programs.refresh(true);
        if (!root.compact) Qt.callLater(sidebar.focusSearch); // Typing already searches
    }

    // `liminal apps open <page>` with the window already open
    IpcHandler {
        target: "programs"
        function open(page: string): void {
            if (page.length > 0) root.open(page);
            root.raise();
            root.requestActivate();
        }
    }

    SystemCommand { id: find }

    Shortcut { sequences: ["Ctrl+F", "Ctrl+K"]; onActivated: sidebar.focusSearch() }
    Shortcut { sequences: ["Ctrl+PgDown", "Ctrl+Tab"]; onActivated: root.step(1) }
    Shortcut { sequences: ["Ctrl+PgUp", "Ctrl+Shift+Tab"]; onActivated: root.step(-1) }
    Shortcut { sequences: ["F5", "Ctrl+R"]; onActivated: if (!Programs.busy) Programs.refresh(true) }
    Shortcut { sequences: [`Alt+${Mirror.back}`, "Back"]; enabled: root.program !== null; onActivated: root.program = null }
    Shortcut {
        sequence: "Escape"
        enabled: root.sidebarOpen || root.program !== null
        onActivated: {
            if (root.sidebarOpen) root.sidebarOpen = false;
            else root.program = null;
        }
    }

    ColumnLayout {
        anchors { fill: parent; margins: root.contentPadding }

        Item { // Titlebar
            visible: Config.options?.windows.showTitlebar
            Layout.fillWidth: true
            Layout.fillHeight: false
            implicitHeight: Math.max(titleText.implicitHeight, closeButton.implicitHeight)
            StyledText {
                id: titleText
                anchors {
                    left: Config.options.windows.centerTitle ? undefined : parent.left
                    horizontalCenter: Config.options.windows.centerTitle ? parent.horizontalCenter : undefined
                    verticalCenter: parent.verticalCenter
                    leftMargin: 12
                }
                color: Appearance.colors.colOnLayer0
                text: root.title
                font {
                    family: Appearance.font.family.title
                    pixelSize: Appearance.font.pixelSize.title
                    variableAxes: Appearance.font.variableAxes.title
                }
            }
        }

        Item {
            Layout.fillWidth: true
            Layout.fillHeight: true

            MouseArea { // Outside the open sidebar
                anchors.fill: parent
                z: 1
                visible: root.compact && root.sidebarOpen
                onClicked: root.sidebarOpen = false
            }
            Rectangle {
                z: 1
                anchors { top: parent.top; bottom: parent.bottom; left: parent.left }
                width: root.compact && !root.sidebarOpen ? 56 : 248
                color: Appearance.m3colors.m3background
                radius: Appearance.rounding.normal
                border.width: root.compact && root.sidebarOpen ? 1 : 0
                border.color: Appearance.colors.colOutlineVariant
                ProgramsSidebar {
                    id: sidebar
                    anchors.fill: parent
                    anchors.margins: root.compact && root.sidebarOpen ? 8 : 0
                    compact: root.compact && !root.sidebarOpen
                    current: root.searching ? "" : root.page
                    onExpandRequested: root.sidebarOpen = true
                    onOpened: page => root.open(page)
                    onTextChanged: root.program = null
                    onAccepted: {
                        root.sidebarOpen = false;
                        results.openFirst();
                    }
                    onListAsked: results.focusList()
                }
            }

            ColumnLayout {
                anchors { fill: parent; leftMargin: root.compact ? 64 : 256 }
                spacing: 8

                Rectangle { // Content container
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    color: Appearance.m3colors.m3surfaceContainerLow
                    radius: Appearance.rounding.windowRounding - root.contentPadding
                    clip: true

                    ColumnLayout {
                        anchors.fill: parent
                        spacing: 0

                        // What has to be solved before anything else
                        SettingNotice {
                            Layout.margins: 16
                            Layout.bottomMargin: 0
                            visible: text.length > 0 && !Programs.busy && Programs.outcome === null
                            readonly property bool cut: Programs.status?.pending !== null && Programs.status?.pending !== undefined
                            error: cut && state !== "copy"
                            icon: error ? "error" : "history"
                            readonly property string state: Programs.status?.elsewhere ?? ""
                            text: cut && state === "copy" ? Translation.tr("The last change was cut halfway, because the computer went off. It has started from the copy made just before, which is fine. Stay with it to keep using the computer as usual.")
                                : error && goBack.visible ? Translation.tr("The last change of programs was cut halfway. Finish it, or go back to how the system was before.")
                                : error ? Translation.tr("The last change of programs was cut halfway. Finish it so that the system is complete.")
                                : state === "copy" ? Translation.tr("You are using an earlier copy of the system. The usual one comes back when you restart, unless you stay with this one.")
                                : state === "restored" ? Translation.tr("Restart to finish going back to the earlier copy.")
                                : session ? Translation.tr("The interface of Umbra has changed with the system. Log out and back in to use it. What you have modified is kept.") : ""
                            readonly property bool session: Programs.status?.session ?? false
                            SettingButton {
                                visible: (Programs.status?.session ?? false) && Programs.status.elsewhere === "" && !Programs.status.pending
                                buttonText: Translation.tr("Log out")
                                primary: true
                                onClicked: Session.logout()
                            }
                            SettingButton {
                                visible: !!Programs.status?.pending && Programs.status.elsewhere === ""
                                buttonText: Translation.tr("Finish it")
                                onClicked: Programs.repair()
                            }
                            SettingButton {
                                id: goBack
                                readonly property string copy: Programs.status?.elsewhere === "copy" ? Programs.status.running : Programs.status?.pending?.copy ?? ""
                                visible: (Programs.status?.copies ?? []).some(c => c.id === copy)
                                buttonText: Programs.status?.elsewhere === "copy" ? Translation.tr("Stay with this one") : Translation.tr("Go back")
                                primary: true
                                onClicked: root.restore(copy)
                            }
                            SettingButton {
                                visible: Programs.status?.elsewhere === "restored" || (Programs.status?.elsewhere === "copy" && !Programs.status.pending)
                                buttonText: Translation.tr("Restart")
                                onClicked: Session.reboot()
                            }
                        }

                        Item {
                            Layout.fillWidth: true
                            Layout.fillHeight: true

                            Loader {
                                anchors.fill: parent
                                active: Config.ready && root.page === "explore"
                                visible: !root.searching && root.program === null
                                sourceComponent: ExplorePage {
                                    onOpened: program => root.show(program)
                                    onCategoryOpened: key => root.open(`category/${key}`)
                                }
                            }
                            Loader {
                                anchors.fill: parent
                                active: Config.ready && root.page === "installed"
                                visible: !root.searching && root.program === null
                                sourceComponent: InstalledPage {
                                    onOpened: program => find.ask(["liminal", "apps", "show", ...Programs.from(program), "--id", program.id, "--", program.package], undefined, p => root.show(p))
                                    onRemoveAsked: program => removeDialog.ask(program)
                                }
                            }
                            Loader {
                                anchors.fill: parent
                                active: Config.ready && root.page === "updates"
                                visible: !root.searching && root.program === null
                                sourceComponent: UpdatesPage {}
                            }
                            Loader {
                                anchors.fill: parent
                                active: Config.ready && root.page === "copies"
                                visible: !root.searching && root.program === null
                                sourceComponent: CopiesPage {
                                    onRestoreAsked: copy => restoreDialog.ask(copy, false)
                                    onForgetAsked: copy => restoreDialog.ask(copy, true)
                                }
                            }
                            ListPage {
                                id: results
                                anchors.fill: parent
                                visible: (root.searching || root.page.startsWith("category/")) && root.program === null
                                text: sidebar.text.trim()
                                category: root.page.startsWith("category/") ? root.page.slice(9) : ""
                                onOpened: program => root.show(program)
                            }
                            Loader {
                                id: programLoader
                                anchors.fill: parent
                                active: root.program !== null
                                sourceComponent: ProgramPage {
                                    program: root.program
                                    onBack: root.program = null
                                    onOtherAsked: program => root.show(program)
                                    onInstallAsked: program => {
                                        jobBar.program = program;
                                        installDialog.ask(program);
                                    }
                                    onRemoveAsked: program => removeDialog.ask(program)
                                }
                                onLoaded: appear.restart()
                                NumberAnimation {
                                    id: appear
                                    target: programLoader
                                    property: "opacity"
                                    from: 0
                                    to: 1
                                    duration: Appearance.timed(140)
                                    easing.type: Easing.OutCubic
                                }
                            }
                            EmptyState {
                                anchors.centerIn: parent
                                visible: root.page === "explore" && !root.searching && root.program === null && Programs.explore === null && Programs.exploreError.length > 0
                                icon: "error"
                                title: Translation.tr("The programs could not be read")
                                text: Programs.exploreError
                                SettingButton {
                                    buttonText: Translation.tr("Try again")
                                    onClicked: Programs.refresh(true)
                                }
                            }
                        }
                    }
                }

                JobBar {
                    id: jobBar
                    Layout.fillWidth: true
                    onRestoreAsked: copy => root.restore(copy)
                    onUpdateAndInstallAsked: packages => Programs.install(packages, true)
                }
            }
        }
    }

    InstallDialog {
        id: installDialog
        onDeclined: programLoader.item?.installDeclined()
    }
    RemoveDialog { id: removeDialog }
    RestoreDialog { id: restoreDialog }
    QuestionDialog {}

    // The last one with the Tab key
    SettingButton {
        id: closeButton
        visible: Config.options?.windows.showTitlebar ?? true
        anchors { top: parent.top; right: parent.right; margins: root.contentPadding }
        symbol: "close"
        tip: Translation.tr("Close")
        onClicked: root.close()
    }
}
