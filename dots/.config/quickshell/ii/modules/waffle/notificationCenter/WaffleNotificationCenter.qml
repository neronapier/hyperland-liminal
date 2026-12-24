import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Hyprland
import qs
import qs.services
import qs.modules.common
import qs.modules.common.widgets

Scope {
    id: root

    Connections {
        target: GlobalStates

        function onSidebarRightOpenChanged() {
            if (GlobalStates.sidebarRightOpen) panelLoader.active = true;
        }
    }

    Loader {
        id: panelLoader
        active: GlobalStates.sidebarRightOpen
        sourceComponent: PanelWindow {
            id: panelWindow
            LayoutMirror {}
            exclusiveZone: 0
            WlrLayershell.namespace: "quickshell:wNotificationCenter"
            WlrLayershell.keyboardFocus: WlrKeyboardFocus.OnDemand
            color: "transparent"

            readonly property bool closing: content.closing
            function reopen() {
                content.open();
                focusGrab.active = true; // A click outside turns it off
            }

            anchors {
                bottom: true
                top: true
                left: Translation.rightToLeft
                right: !Translation.rightToLeft
            }

            implicitWidth: content.implicitWidth
            implicitHeight: content.implicitHeight

            HyprlandFocusGrab {
                id: focusGrab
                active: true
                windows: [panelWindow]
                onCleared: content.close();
            }

            Connections {
                target: GlobalStates
                function onSidebarRightOpenChanged() {
                    if (GlobalStates.sidebarRightOpen) panelWindow.reopen();
                    else content.close();
                }
            }

            NotificationCenterContent {
                id: content
                anchors.fill: parent

                onClosed: {
                    GlobalStates.sidebarRightOpen = false;
                    panelLoader.active = false;
                }
            }
        }
    }

    // Closed with Escape or a click outside it counts as open until it has gone: asked for meanwhile, it comes back
    function toggleOpen() {
        if (GlobalStates.sidebarRightOpen && panelLoader.item?.closing) panelLoader.item.reopen();
        else GlobalStates.sidebarRightOpen = !GlobalStates.sidebarRightOpen;
    }

    IpcHandler {
        target: "sidebarRight"

        function toggle() {
            root.toggleOpen();
        }
    }

    GlobalShortcut {
        name: "sidebarRightToggle"
        description: "Toggles notification center on press"

        onPressed: root.toggleOpen();
    }
}
