import QtQuick
import QtQuick.Layouts

// One of the rounded bars at the bottom, like those of the lock screen.
Rectangle {
    required property Theme theme
    default property alias content: row.data
    implicitHeight: 56
    implicitWidth: row.implicitWidth + 16
    radius: height / 2
    color: theme.surface
    Behavior on color { ColorAnimation { duration: 200 } }
    // So that clicks between the buttons do not reach the background.
    MouseArea { anchors.fill: parent }
    RowLayout {
        id: row
        anchors { fill: parent; margins: 8 }
        spacing: 4
    }
}
