import QtQuick
import QtQuick.Layouts
import qs.modules.common.widgets

/** A row with a short list. `options` are {name, value}. */
SettingRow {
    id: root
    property var options: []
    property var value
    property real choiceWidth: 230

    signal picked(var value)

    StyledComboBox {
        id: box
        Layout.fillWidth: false
        Layout.preferredWidth: root.choiceWidth
        implicitHeight: 36
        activeFocusOnTab: true
        model: root.options
        textRole: "name"
        valueRole: "value"
        currentIndex: root.options.findIndex(o => o.value === root.value)
        Accessible.name: root.title
        onActivated: index => {
            const value = root.options[index].value;
            box.currentIndex = Qt.binding(() => root.options.findIndex(o => o.value === root.value));
            if (value !== root.value) root.picked(value);
        }
        // The wheel belongs to the page.
        wheelEnabled: false
        FocusRing { radius: height / 2 }
    }
}
