import QtQuick
import qs.services

/** Someone is looking at the figures of the graphics card. Without any, nobody asks the card. */
QtObject {
    id: root
    property bool active: false
    property bool counted: false

    function count(on: bool) {
        if (on === root.counted) return;
        root.counted = on;
        GpuUsage.readers += on ? 1 : -1;
    }
    onActiveChanged: root.count(root.active)
    Component.onCompleted: root.count(root.active)
    Component.onDestruction: root.count(false)
}
