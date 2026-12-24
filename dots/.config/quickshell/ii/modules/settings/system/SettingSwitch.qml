import QtQuick
import qs.modules.common.widgets

/** `checked` is how it is; what the user wants shows at once and `changed` asks for it. */
SettingRow {
    id: root
    Accessible.ignored: true // Its control says it all
    property bool checked: false
    property bool busy: false
    property var wanted: undefined
    readonly property bool shown: root.wanted ?? root.checked

    signal changed(bool on)

    tappable: true
    onClicked: root.toggle()

    function takeFocus() {
        control.forceActiveFocus(Qt.TabFocusReason);
    }
    function toggle() {
        if (!root.enabled || root.busy) return;
        root.wanted = !root.shown;
        if (!root.busy) settle.restart();
        root.changed(root.wanted);
    }

    onCheckedChanged: root.wanted = undefined
    // If the change was not made, it goes back to how it is.
    onBusyChanged: root.busy ? settle.stop() : settle.restart()
    Timer {
        id: settle
        interval: 900
        onTriggered: root.wanted = undefined
    }

    StyledSwitch {
        id: control
        opacity: root.enabled ? 1 : 0.5
        checked: root.shown
        activeFocusOnTab: true
        Accessible.name: root.title
        Accessible.description: root.subtitle
        Keys.onReturnPressed: root.toggle()
        Keys.onEnterPressed: root.toggle()
        onClicked: {
            root.toggle();
            control.checked = Qt.binding(() => root.shown);
        }
    }
}
