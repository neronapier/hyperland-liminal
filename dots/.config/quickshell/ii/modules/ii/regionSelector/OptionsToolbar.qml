pragma ComponentBehavior: Bound
import qs
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.services
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Qt5Compat.GraphicalEffects
import Quickshell
import Quickshell.Io
import Quickshell.Wayland
import Quickshell.Hyprland

// Options toolbar
Toolbar {
    id: root

    // Use a synchronizer on these
    property var action
    property var selectionMode: RegionSelection.SelectionMode.RectCorners
    // Signals
    signal dismiss()

    ToolbarTabBar {
        id: tabBar
        tabButtonList: [
            {"icon": "activity_zone", "name": Translation.tr("Rect")},
            {"icon": "gesture", "name": Translation.tr("Circle")}
        ]
        currentIndex: root.selectionMode === RegionSelection.SelectionMode.RectCorners ? 0 : 1
        onCurrentIndexChanged: {
            root.selectionMode = currentIndex === 0 ? RegionSelection.SelectionMode.RectCorners : RegionSelection.SelectionMode.Circle;
        }
    }

    IconToolbarButton {
        visible: [RegionSelection.SnipAction.Record, RegionSelection.SnipAction.RecordWithSound].includes(root.action)
        text: toggled ? "mic" : "mic_off"
        toggled: Config.options.screenRecord.microphone
        Accessible.checkable: true
        Accessible.checked: toggled
        onClicked: Config.options.screenRecord.microphone = !Config.options.screenRecord.microphone
        StyledToolTip {
            text: Translation.tr("Record the microphone")
        }
    }
}
