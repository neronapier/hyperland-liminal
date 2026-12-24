import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system

/** A program in a list, with something about it on the right. */
Item {
    id: root
    required property var program
    property string subtitle: root.program.summary ?? ""
    property string detail
    property bool current: false
    property bool clickable: true
    /** Free space at the sides. The icon falls 12 further in. */
    property real side: 0
    default property alias controls: controlRow.data

    signal clicked()

    implicitHeight: 64
    Accessible.role: Accessible.ListItem
    Accessible.name: root.program.name
    Accessible.description: line.text

    Rectangle {
        anchors { fill: parent; leftMargin: root.side; rightMargin: root.side }
        radius: Appearance.rounding.small
        color: mouse.pressed ? Appearance.colors.colLayer2Active : mouse.containsMouse ? Appearance.colors.colLayer2Hover : "transparent"
        FocusRing {
            visible: root.current
            anchors.margins: 0
            radius: parent.radius
        }
    }
    MouseArea {
        id: mouse
        anchors { fill: parent; leftMargin: root.side; rightMargin: root.side }
        enabled: root.clickable
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onClicked: root.clicked()
    }
    RowLayout {
        anchors { fill: parent; leftMargin: root.side + 12; rightMargin: root.side + 12 }
        spacing: 14
        ProgramIcon {
            icon: root.program.icon
            name: root.program.name
            program: root.program.id.length > 0
            size: 40
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 1
            StyledText {
                Layout.fillWidth: true
                text: root.program.name
                textFormat: Text.PlainText
                color: Appearance.colors.colOnSurface
                elide: Text.ElideRight
            }
            StyledText {
                id: line
                Layout.fillWidth: true
                visible: text.length > 0
                text: [root.program.repo === "flathub" ? "Flathub" : "", root.subtitle].filter(t => t.length > 0).join(" · ")
                textFormat: Text.PlainText
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
                elide: Text.ElideRight
            }
        }
        StyledText {
            text: root.detail
            font.pixelSize: Appearance.font.pixelSize.smallie
            color: Appearance.colors.colOnSurfaceVariant
        }
        RowLayout {
            id: controlRow
            spacing: 4
        }
    }
}
