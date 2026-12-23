import QtQuick
import Quickshell
import qs
import qs.modules.common.widgets

Item {
    id: root
    implicitWidth: month.implicitWidth
    implicitHeight: month.implicitHeight + 20

    WheelHandler {
        onWheel: event => month.move(event.angleDelta.y > 0 ? -1 : 1)
    }
    MonthGrid {
        id: month
        anchors.centerIn: parent
        cell: 42
        onActivated: {
            GlobalStates.sidebarRightOpen = false;
            Quickshell.execDetached(["liminal", "settings", "calendar"]);
        }
    }
}
