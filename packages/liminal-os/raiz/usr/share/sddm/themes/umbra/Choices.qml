import QtQuick
import QtQuick.Controls.Basic

// A list over the button that opens it. `items`: [{ name, detail }]
Popup {
    id: root
    required property Theme theme
    property var items: []
    property int current: 0
    signal chosen(int index)
    signal reached(int index)
    y: -height - 18
    x: parent ? Math.round((parent.width - width) / 2) : 0
    width: Math.max(220, Math.min(340, measure.width + 76))
    height: Math.min(list.contentHeight + 16, 440)
    padding: 8
    focus: true
    modal: false
    onAboutToShow: {
        list.currentIndex = current;
        list.positionViewAtIndex(current, ListView.Contain);
    }
    onOpened: reached(list.currentIndex)
    enter: Transition {
        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 140; easing.type: Easing.OutCubic }
    }
    exit: Transition {
        NumberAnimation { property: "opacity"; to: 0; duration: 90 }
    }
    background: Rectangle { radius: 24; color: root.theme.surface }
    TextMetrics {
        id: measure
        font { family: "Google Sans Flex"; pixelSize: 15 }
        text: root.items.reduce((a, b) => b.name.length > a.length ? b.name : a, "")
    }
    contentItem: ListView {
        id: list
        LayoutMirroring.enabled: root.theme.rightToLeft // A popup does not get it from the window
        LayoutMirroring.childrenInherit: true
        clip: true
        focus: true
        model: root.items
        keyNavigationWraps: true
        onCurrentIndexChanged: if (root.opened) root.reached(currentIndex)
        boundsBehavior: Flickable.StopAtBounds
        Keys.onReturnPressed: root.pick(currentIndex)
        Keys.onEnterPressed: root.pick(currentIndex)
        Keys.onSpacePressed: root.pick(currentIndex)
        delegate: Rectangle {
            id: item
            required property var modelData
            required property int index
            width: ListView.view.width
            height: modelData.detail ? 54 : 42
            radius: 16
            color: index === root.current ? root.theme.selected : index === list.currentIndex ? root.theme.hover : "transparent"
            border { width: index === list.currentIndex && index === root.current ? 2 : 0; color: root.theme.primary }
            Column {
                anchors { left: parent.left; right: check.left; verticalCenter: parent.verticalCenter; leftMargin: 14; rightMargin: 8 }
                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignLeft // Set, or a name would go to the side of its alphabet
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: item.modelData.name
                    color: item.index === root.current ? root.theme.selectedInk : root.theme.text
                    font { family: "Google Sans Flex"; pixelSize: 15 }
                }
                Text {
                    width: parent.width
                    horizontalAlignment: Text.AlignLeft
                    visible: !!item.modelData.detail
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: item.modelData.detail ?? ""
                    color: item.index === root.current ? root.theme.selectedInk : root.theme.subtext
                    font { family: "Google Sans Flex"; pixelSize: 13 }
                }
            }
            Icon {
                id: check
                anchors { right: parent.right; rightMargin: 12; verticalCenter: parent.verticalCenter }
                size: 20
                text: item.index === root.current ? "check" : ""
                color: root.theme.selectedInk
            }
            MouseArea {
                anchors.fill: parent
                hoverEnabled: true
                onEntered: list.currentIndex = item.index
                onClicked: root.pick(item.index)
            }
        }
    }
    function pick(index) {
        close();
        if (index >= 0) chosen(index);
    }
}
