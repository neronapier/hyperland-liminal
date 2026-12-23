import QtQuick
import QtQuick.Controls
import qs.modules.common
import qs.modules.common.widgets

/** One of several rows of which only one can be chosen. */
SettingRow {
    id: root
    property bool active: false
    signal chosen()

    leading: StyledRadioButton {
        implicitWidth: 24
        checked: root.active
        activeFocusOnTab: true
        Accessible.name: root.title
        Keys.onReturnPressed: root.chosen()
        Keys.onEnterPressed: root.chosen()
        onClicked: {
            root.chosen();
            checked = Qt.binding(() => root.active);
        }
        FocusRing { radius: height / 2 }
    }
    HoverHandler { cursorShape: Qt.PointingHandCursor }
    TapHandler { onTapped: root.chosen() }
}
