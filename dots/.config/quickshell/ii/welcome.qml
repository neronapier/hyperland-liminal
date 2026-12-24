//@ pragma UseQApplication
//@ pragma AppId umbra
//@ pragma Env QS_NO_RELOAD_POPUP=1
//@ pragma Env QT_QUICK_CONTROLS_STYLE=Basic
//@ pragma Env QT_QUICK_FLICKABLE_WHEEL_DECELERATION=10000

// Adjust this to make the app smaller or larger
//@ pragma Env QT_SCALE_FACTOR=1

import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import Quickshell.Hyprland
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.instalador
import qs.modules.bienvenida

ApplicationWindow {
    id: root
    LayoutMirroring.enabled: Translation.rightToLeft
    LayoutMirroring.childrenInherit: true

    property int page: 0
    readonly property bool last: page === pages.count - 1

    visible: Translation.ready
    title: "Umbra" // rules.lua finds the window by it
    width: 900
    height: 660
    minimumWidth: 760
    minimumHeight: 600
    color: Appearance.m3colors.m3background
    onClosing: Qt.quit()

    Component.onCompleted: {
        MaterialThemeLoader.reapplyTheme();
        Config.readWriteDelay = 0; // Only one option changes at a time
        nextButton.forceActiveFocus();
    }

    function go(to) {
        if (to < 0 || to >= pages.count)
            return;
        page = to;
        nextButton.forceActiveFocus();
    }

    // It floats above everything: when another window opens, it goes beside it instead of covering it
    Connections {
        target: Hyprland
        function onRawEvent(event) {
            if (event.name !== "openwindow" || /^[^,]*,[^,]*,umbra,/.test(event.data)) return;
            Hyprland.dispatch(`hl.dsp.window.float({ action = "off", window = "class:^umbra$" })`);
        }
    }

    Shortcut { sequence: "Esc"; onActivated: root.close() }
    Shortcut { sequences: [`Alt+${Mirror.back}`, "Ctrl+PgUp"]; onActivated: root.go(root.page - 1) }
    Shortcut { sequences: [`Alt+${Mirror.forward}`, "Ctrl+PgDown"]; onActivated: root.go(root.page + 1) }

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
            RippleButton {
                anchors.right: parent.right
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                implicitWidth: 32
                implicitHeight: 32
                buttonRadius: Appearance.rounding.full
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

        StackLayout {
            id: pages
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.leftMargin: 40
            Layout.rightMargin: 40
            currentIndex: root.page
            StartPage {}
            LookPage {}
            BarPage {}
            KeysPage {}
        }

        Item {
            Layout.fillWidth: true
            Layout.leftMargin: 40
            Layout.rightMargin: 40
            implicitHeight: 82

            ActionButton {
                id: backButton
                anchors.left: parent.left
                anchors.verticalCenter: parent.verticalCenter
                visible: root.page > 0
                buttonText: Translation.tr("Back")
                onClicked: root.go(root.page - 1)
            }
            Row {
                anchors.centerIn: parent
                spacing: 8
                Accessible.role: Accessible.PageTabList
                Accessible.name: Translation.tr("Page %1 of %2").arg(root.page + 1).arg(pages.count)
                Repeater {
                    model: pages.count
                    Rectangle {
                        required property int index
                        width: index === root.page ? 20 : 8
                        height: 8
                        radius: 4
                        color: index === root.page ? Appearance.colors.colPrimary : Appearance.colors.colOutlineVariant
                    }
                }
            }
            ActionButton {
                id: nextButton
                anchors.right: parent.right
                anchors.verticalCenter: parent.verticalCenter
                primary: true
                buttonText: root.last ? Translation.tr("Finish") : root.page === 0 ? Translation.tr("Get started") : Translation.tr("Next")
                onClicked: root.last ? root.close() : root.go(root.page + 1)
            }
        }
    }
}
