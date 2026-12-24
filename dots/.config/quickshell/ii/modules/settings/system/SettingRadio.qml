import QtQuick
import QtQuick.Controls
import qs.modules.common
import qs.modules.common.widgets

/** One of several rows of which only one can be chosen. */
SettingRow {
    id: root
    Accessible.ignored: true // Its control says it all
    property bool active: false
    signal chosen()

    tappable: true
    onClicked: root.chosen()

    leading: StyledRadioButton {
        implicitWidth: 24
        checked: root.active
        activeFocusOnTab: true
        Accessible.name: root.title
        Accessible.description: root.subtitle
        Keys.onReturnPressed: root.chosen()
        Keys.onEnterPressed: root.chosen()
        onClicked: {
            root.chosen();
            checked = Qt.binding(() => root.active);
        }
    }
}
