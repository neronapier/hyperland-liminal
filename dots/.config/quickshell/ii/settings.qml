//@ pragma UseQApplication
//@ pragma AppId liminal-ajustes
//@ pragma Env QS_NO_RELOAD_POPUP=1
//@ pragma Env QT_QUICK_CONTROLS_STYLE=Basic
//@ pragma Env QT_QUICK_FLICKABLE_WHEEL_DECELERATION=10000

// Adjust this to make the app smaller or larger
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
import qs.modules.settings
import qs.modules.settings.system

ApplicationWindow {
    id: root
    LayoutMirroring.enabled: Translation.rightToLeft
    LayoutMirroring.childrenInherit: true
    property real contentPadding: 8
    property string currentPage: ""
    property string pendingSection: ""
    readonly property bool compact: root.width < 900
    property bool sidebarOpen: false
    readonly property var pageInfo: SettingsIndex.pages.find(p => p.id === root.currentPage) ?? SettingsIndex.pages[0]

    visible: Translation.ready
    onClosing: event => {
        event.accepted = false;
        root.leave(() => Qt.quit());
    }
    title: Translation.tr("Settings")

    function open(page: string, section: string) {
        const known = SettingsIndex.pages.some(p => p.id === page);
        root.sidebarOpen = false;
        if (known && page !== root.currentPage) {
            root.leave(() => {
                root.pendingSection = section;
                root.currentPage = page;
            });
            return;
        }
        root.pendingSection = section;
        root.reveal();
    }

    /** Before leaving a page: if something in it is not saved, it asks. */
    function leave(then: var) {
        if ((pageLoader.item?.losing ?? "").length === 0) return then();
        leaving.then = then;
        leaving.open();
    }
    SettingDialog {
        id: leaving
        property var then: null
        title: Translation.tr("Leave without saving?")
        description: pageLoader.item?.losing ?? ""
        acceptText: Translation.tr("Leave without saving")
        cancelText: Translation.tr("Stay")
        danger: true
        onAccepted: {
            leaving.close();
            pageLoader.item?.discard();
            leaving.then();
        }
    }

    function step(by: int) {
        const all = SettingsIndex.pages;
        const at = all.findIndex(p => p.id === root.currentPage);
        root.open(all[(at + by + all.length) % all.length].id, "");
    }

    function reveal() {
        if (root.pendingSection.length === 0 || pageLoader.status !== Loader.Ready) return;
        const section = root.pendingSection;
        root.pendingSection = "";
        if (pageLoader.item.reveal) Qt.callLater(() => pageLoader.item?.reveal(section));
    }

    Component.onCompleted: {
        MaterialThemeLoader.reapplyTheme()
        Config.readWriteDelay = 0 // Settings app always only sets one var at a time so delay isn't needed
        const [page, section] = (Quickshell.env("LIMINAL_SETTINGS_PAGE") ?? "").split("/");
        root.currentPage = SettingsIndex.pages.some(p => p.id === page) ? page : SettingsIndex.pages[0].id;
        root.pendingSection = section ?? "";
        if (!root.compact) Qt.callLater(sidebar.focusSearch); // Typing already searches
    }

    // `liminal settings <page>` with the window already open
    IpcHandler {
        target: "settings"
        function open(page: string): void {
            const [id, section] = page.split("/");
            if (id.length > 0) root.open(id, section ?? "");
            root.raise();
            root.requestActivate();
        }
    }

    minimumWidth: 640
    minimumHeight: 480
    width: 1100
    height: 750
    color: Appearance.m3colors.m3background

    Shortcut { sequences: ["Ctrl+F", "Ctrl+K"]; onActivated: sidebar.focusSearch() }
    Shortcut { sequences: ["Ctrl+PgDown", "Ctrl+Tab"]; onActivated: root.step(1) }
    Shortcut { sequences: ["Ctrl+PgUp", "Ctrl+Shift+Tab"]; onActivated: root.step(-1) }
    Shortcut { sequence: "Escape"; enabled: root.sidebarOpen; onActivated: root.sidebarOpen = false }

    ColumnLayout {
        anchors {
            fill: parent
            margins: root.contentPadding
        }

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
                text: Translation.tr("Settings")
                font {
                    family: Appearance.font.family.title
                    pixelSize: Appearance.font.pixelSize.title
                    variableAxes: Appearance.font.variableAxes.title
                }
            }
        }

        Item {
            id: body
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
                SettingsSidebar {
                    id: sidebar
                    anchors.fill: parent
                    anchors.margins: root.compact && root.sidebarOpen ? 8 : 0
                    compact: root.compact && !root.sidebarOpen
                    current: root.currentPage
                    onExpandRequested: root.sidebarOpen = true
                    onOpened: (page, section) => root.open(page, section)
                }
            }

            Rectangle { // Content container
                anchors {
                    fill: parent
                    leftMargin: root.compact ? 64 : 256
                }
                color: Appearance.m3colors.m3surfaceContainerLow
                radius: Appearance.rounding.windowRounding - root.contentPadding

                Loader {
                    id: pageLoader
                    anchors.fill: parent
                    active: Config.ready && root.currentPage.length > 0
                    source: active ? `modules/settings/${root.pageInfo.file}` : ""
                    onLoaded: {
                        if (!item.title) item.title = Qt.binding(() => root.pageInfo.name);
                        appear.restart();
                        root.reveal();
                    }
                    NumberAnimation {
                        id: appear
                        target: pageLoader
                        property: "opacity"
                        from: 0
                        to: 1
                        duration: 160
                        easing.type: Easing.OutCubic
                    }
                }
            }
        }
    }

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
