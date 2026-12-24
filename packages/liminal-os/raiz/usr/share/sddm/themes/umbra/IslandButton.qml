import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

Button {
    id: root
    required property Theme theme
    property string symbol
    property string tip
    property bool main: false
    property bool active: false
    readonly property color ink: main ? theme.primaryInk : active ? theme.selectedInk : theme.subtext
    Layout.fillHeight: true
    implicitWidth: text.length > 0 ? row.implicitWidth + 24 : 40
    // What the screen reader says of it
    readonly property string spoken: text.length > 0 ? `${tip}: ${label || text}` : tip
    property string label
    Accessible.name: spoken
    Keys.onReturnPressed: clicked()
    Keys.onEnterPressed: clicked()
    scale: down ? 0.96 : 1
    Behavior on scale { NumberAnimation { duration: 120; easing.type: Easing.OutCubic } }
    background: Rectangle {
        radius: height / 2
        color: root.main ? root.theme.primary : root.active ? root.theme.selected : root.hovered ? root.theme.hover : "transparent"
        opacity: root.main && root.hovered ? 0.9 : 1
        border { width: root.visualFocus ? 2 : 0; color: root.main ? root.theme.text : root.theme.primary }
    }
    contentItem: Item {
        Row {
            id: row
            anchors.centerIn: parent
            spacing: 6
            Icon { anchors.verticalCenter: parent.verticalCenter; text: root.symbol; color: root.ink; fill: root.text.length > 0 ? 1 : 0 }
            Text {
                visible: text.length > 0
                anchors.verticalCenter: parent.verticalCenter
                text: root.text
                textFormat: Text.PlainText
                width: Math.min(implicitWidth, 200)
                elide: Text.ElideRight
                color: root.ink
                font { family: "Google Sans Flex"; pixelSize: 15 }
            }
        }
    }
    ToolTip {
        id: bubble
        visible: root.hovered && !root.active
        delay: 500
        y: -height - 14
        text: root.tip
        contentItem: Text { text: bubble.text; color: root.theme.text; font { family: "Google Sans Flex"; pixelSize: 13 } }
        background: Rectangle { radius: 10; color: root.theme.field }
        padding: 8
    }
}
