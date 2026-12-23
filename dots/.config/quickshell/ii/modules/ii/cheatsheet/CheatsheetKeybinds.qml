pragma ComponentBehavior: Bound

import qs.services
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import QtQuick
import QtQuick.Layouts
import Quickshell

Item {
    id: root
    property real padding: 4
    // The whole list fits in 1500 px; in a narrower screen the letters are smaller, while they can be read
    readonly property real fit: Math.max(0.84, Math.min(1, ((QsWindow?.window?.screen.width ?? 1600) - 100) / 1500))
    implicitWidth: Math.min(flow.implicitWidth + 2 * Appearance.rounding.small, (QsWindow?.window?.screen.width ?? 0) - 100)
    implicitHeight: (QsWindow?.window?.screen.height ?? 0) * 0.72

    // The long ones first, so that the short ones fill the column below them
    readonly property var order: ["Shell", "Session", "Utilities", "Media", "Screen", "Window", "Workspace", "App"]
    readonly property var categories: [...HyprlandKeybinds.keybindCategories].sort((a, b) => (order.indexOf(a) + 1 || 99) - (order.indexOf(b) + 1 || 99))

    StyledFlickable {
        id: flickable
        clip: true
        anchors.fill: parent
        anchors.margins: Appearance.rounding.small
        contentHeight: flow.height
        contentWidth: flow.implicitWidth
        Flow {
            id: flow
            // In a very low screen the longest category does not fit, and it scrolls
            height: Math.max(flickable.height, ...[...flow.children].map(c => c.implicitHeight))
            flow: Flow.TopToBottom
            spacing: 10 * root.fit
            Repeater {
                model: [...root.categories, ""]
                delegate: CheatsheetKeybindsCategory {
                    required property var modelData
                    categoryName: modelData
                    fit: root.fit
                }
            }
        }
    }

    MouseArea { // The wheel moves it sideways, after what is left below
        anchors.fill: flickable
        acceptedButtons: Qt.NoButton
        onWheel: wheel => {
            const delta = wheel.angleDelta.x || wheel.angleDelta.y;
            const end = Math.max(0, flickable.contentWidth - flickable.width);
            const bottom = Math.max(0, flickable.contentHeight - flickable.height);
            if (delta < 0 ? flickable.contentY < bottom : flickable.contentX <= 0)
                flickable.contentY = Math.max(0, Math.min(flickable.contentY - delta, bottom));
            else
                flickable.contentX = Math.max(0, Math.min(flickable.contentX - delta, end));
        }
    }

    ScrollEdgeFade {
        target: flickable
        vertical: false
        color: Appearance.colors.colLayer0Base
    }
}
