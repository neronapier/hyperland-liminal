pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import qs.modules.common
import qs.modules.common.widgets

/** Always visible list of `{key, name}` to pick one. Typing jumps to what starts that way. */
Rectangle {
    id: root

    property var options: []
    property string value: ""
    property string label: ""
    signal chosen(string key)

    property string typed: ""

    radius: Appearance.rounding.small
    color: Appearance.colors.colLayer2
    border.width: list.activeFocus ? 2 : 1
    border.color: list.activeFocus ? Appearance.colors.colPrimary : Appearance.colors.colOutlineVariant

    function focusList() {
        list.forceActiveFocus(Qt.TabFocusReason);
        root.reveal();
    }
    function reveal() {
        list.currentIndex = root.options.findIndex(o => o.key === root.value);
        list.positionViewAtIndex(Math.max(0, list.currentIndex), ListView.Center);
    }
    onOptionsChanged: Qt.callLater(root.reveal)
    Component.onCompleted: Qt.callLater(root.reveal)

    Timer {
        id: typing
        interval: 900
        onTriggered: root.typed = ""
    }

    ListView {
        id: list
        anchors.fill: parent
        anchors.margins: 5
        clip: true
        model: root.options
        activeFocusOnTab: true
        boundsBehavior: Flickable.StopAtBounds
        highlightMoveDuration: 0
        keyNavigationEnabled: false
        Accessible.role: Accessible.List
        Accessible.name: root.label
        ScrollBar.vertical: StyledScrollBar { policy: list.contentHeight > list.height ? ScrollBar.AlwaysOn : ScrollBar.AlwaysOff }

        function go(i) {
            const to = Math.max(0, Math.min(count - 1, i));
            currentIndex = to;
            positionViewAtIndex(to, ListView.Contain);
            if (root.options[to].key !== root.value)
                root.chosen(root.options[to].key);
        }
        readonly property int pageRows: Math.max(1, Math.floor(height / 32) - 1)
        Keys.onPressed: event => {
            const moves = {
                [Qt.Key_Down]: 1, [Qt.Key_Up]: -1, [Qt.Key_PageDown]: pageRows, [Qt.Key_PageUp]: -pageRows,
                [Qt.Key_Home]: -count, [Qt.Key_End]: count
            };
            if (moves[event.key] !== undefined) {
                go(currentIndex + moves[event.key]);
                event.accepted = true;
            } else if (/^[^\s\x00-\x1f\x7f]$/.test(event.text) && !(event.modifiers & (Qt.ControlModifier | Qt.AltModifier))) {
                root.typed += Setup.plain(event.text);
                typing.restart();
                const i = root.options.findIndex(o => Setup.plain(o.name).startsWith(root.typed));
                if (i >= 0)
                    go(i);
                event.accepted = true;
            }
        }

        delegate: Rectangle {
            id: item
            required property var modelData
            required property int index
            readonly property bool picked: modelData.key === root.value
            width: ListView.view.width
            height: 32
            radius: Appearance.rounding.verysmall
            color: picked ? Appearance.colors.colSecondaryContainer : mouse.containsMouse ? Appearance.colors.colLayer2Hover : "transparent"
            StyledText {
                anchors.fill: parent
                anchors.leftMargin: 10
                anchors.rightMargin: 14
                text: item.modelData.name
                color: item.picked ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnSurface
                elide: Text.ElideRight
            }
            MouseArea {
                id: mouse
                anchors.fill: parent
                hoverEnabled: true
                cursorShape: Qt.PointingHandCursor
                onClicked: {
                    list.forceActiveFocus(Qt.MouseFocusReason);
                    list.go(item.index);
                }
            }
        }
    }
}
