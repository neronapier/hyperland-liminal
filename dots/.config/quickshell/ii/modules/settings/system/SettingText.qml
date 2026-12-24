import QtQuick
import QtQuick.Layouts
import qs.modules.common

/** A row where something is written, kept as it is typed. `wide` puts the box below, with the whole width. */
SettingRow {
    id: root
    Accessible.ignored: true // Its control says it all
    property string value
    property string placeholder
    property bool wide: false
    /** Empty would break what uses it: it is not kept, and on leaving the box it goes back. */
    property bool needed: false
    property real fieldWidth: 230

    signal edited(string text)

    component Box: SettingField {
        id: box
        opacity: root.enabled ? 1 : 0.5
        placeholder: root.placeholder
        input.Accessible.name: root.title
        input.Accessible.description: root.subtitle
        input.onTextEdited: {
            if (!root.needed || box.text.trim().length > 0) root.edited(box.text);
        }
        input.onActiveFocusChanged: if (!input.activeFocus) box.take()
        Component.onCompleted: {
            box.take();
            input.cursorPosition = 0;
        }
        function take() {
            if (box.text !== root.value) box.text = root.value;
        }
        Connections {
            target: root
            function onValueChanged() {
                if (!box.input.activeFocus) box.take();
            }
        }
    }

    Loader {
        active: !root.wide
        visible: active
        Layout.preferredWidth: root.fieldWidth
        sourceComponent: Box {}
    }
    below: Loader {
        active: root.wide
        visible: active
        Layout.fillWidth: true
        sourceComponent: Box {}
    }
}
