import QtQuick
import QtQuick.Layouts
import qs.modules.common.widgets

/** Chooses a day. */
SettingDialog {
    id: root
    property date day: new Date()
    signal picked(date day)
    dialogWidth: 350
    onAccepted: {
        root.close();
        root.picked(grid.selected);
    }
    onAboutToShow: grid.pick(root.day)
    MonthGrid {
        id: grid
        Layout.alignment: Qt.AlignHCenter
        onActivated: root.submit()
    }
}
