import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

/** A title and its rows, together on one surface. */
ColumnLayout {
    id: root
    property string title
    property string description
    /** Name for the search, which scrolls up to here. */
    property string section
    /** Sections that are found here while they are hidden: the group has what brings them out. */
    property var leadsTo: []
    property alias actions: actionRow.data
    default property alias rows: rowColumn.data

    Layout.fillWidth: true
    spacing: 8

    function flash() {
        flashAnimation.restart();
    }

    RowLayout {
        visible: root.title.length > 0
        Layout.fillWidth: true
        Layout.leftMargin: 4
        spacing: 6
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2
            StyledText {
                Layout.fillWidth: true
                text: root.title
                font.pixelSize: Appearance.font.pixelSize.normal
                font.weight: Font.DemiBold
                color: Appearance.colors.colOnLayer1
                Accessible.role: Accessible.Heading
                Accessible.name: text
            }
            StyledText {
                Layout.fillWidth: true
                visible: root.description.length > 0
                text: root.description
                wrapMode: Text.Wrap
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        RowLayout {
            id: actionRow
            Layout.fillWidth: false
            spacing: 6
        }
    }

    Rectangle {
        Layout.fillWidth: true
        implicitHeight: rowColumn.implicitHeight + 8
        radius: Appearance.rounding.normal
        color: Appearance.colors.colSurfaceContainerHigh

        ColumnLayout {
            id: rowColumn
            anchors.left: parent.left
            anchors.right: parent.right
            anchors.top: parent.top
            anchors.margins: 4
            spacing: 0
        }
        Rectangle {
            id: flashRing
            anchors.fill: parent
            radius: parent.radius
            color: "transparent"
            border.width: 2
            border.color: Appearance.colors.colPrimary
            opacity: 0
            SequentialAnimation {
                id: flashAnimation
                NumberAnimation { target: flashRing; property: "opacity"; to: 1; duration: 150; easing.type: Easing.OutCubic }
                PauseAnimation { duration: 900 }
                NumberAnimation { target: flashRing; property: "opacity"; to: 0; duration: 400; easing.type: Easing.OutCubic }
            }
        }
    }
}
