import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** One line of a group: what it is, how it is now and, on the right, how to change it. */
Item {
    id: root
    property string icon
    property string title
    property string subtitle
    property bool clickable: false
    /** The whole row answers to the mouse for the control that it has. */
    property bool tappable: false
    /** Leaves the place of the arrow, to line up with other rows that have it. */
    property bool arrowSpace: root.clickable
    property Component leading: null
    default property alias controls: controlRow.data
    /** Below the line, when it needs the whole width. */
    property alias below: belowColumn.data

    signal clicked()

    Layout.fillWidth: true
    implicitHeight: column.implicitHeight
    activeFocusOnTab: root.clickable
    Accessible.role: root.clickable ? Accessible.Button : Accessible.StaticText
    Accessible.name: root.title
    Accessible.description: root.subtitle
    Keys.onReturnPressed: event => root.press(event)
    Keys.onEnterPressed: event => root.press(event)
    Keys.onSpacePressed: event => root.press(event)
    function press(event) {
        event.accepted = root.clickable;
        if (root.clickable) root.clicked();
    }

    Rectangle {
        anchors.fill: parent
        radius: Appearance.rounding.verysmall
        color: !root.enabled ? "transparent" : mouse.pressed ? Appearance.colors.colLayer2Active : mouse.containsMouse ? Appearance.colors.colLayer2Hover : "transparent"
        Behavior on color {
            animation: Appearance.animation.elementMoveFast.colorAnimation.createObject(this)
        }
    }
    MouseArea {
        id: mouse
        anchors.fill: parent
        enabled: root.clickable || root.tappable
        hoverEnabled: enabled
        cursorShape: enabled ? Qt.PointingHandCursor : Qt.ArrowCursor
        onClicked: root.clicked()
    }
    Rectangle {
        anchors.fill: parent
        visible: root.clickable && root.activeFocus
        radius: Appearance.rounding.verysmall
        color: "transparent"
        border.width: 2
        border.color: Appearance.colors.colPrimary
    }

    ColumnLayout {
        id: column
        anchors.left: parent.left
        anchors.right: parent.right
        spacing: 0

        RowLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 16
            Layout.rightMargin: 12
            Layout.minimumHeight: 56
            spacing: 14

            Loader {
                Layout.topMargin: 10
                Layout.bottomMargin: 10
                active: root.leading !== null
                visible: active
                sourceComponent: root.leading
            }
            MaterialSymbol {
                visible: root.icon.length > 0 && root.leading === null
                Layout.preferredWidth: 24
                horizontalAlignment: Text.AlignHCenter
                text: root.icon
                iconSize: 22
                color: Appearance.colors.colOnSurfaceVariant
                opacity: root.enabled ? 1 : 0.5
            }
            ColumnLayout {
                Layout.fillWidth: true
                Layout.topMargin: 8
                Layout.bottomMargin: 8
                spacing: 1
                StyledText {
                    Layout.fillWidth: true
                    text: root.title
                    textFormat: Text.PlainText
                    color: Appearance.colors.colOnLayer2
                    opacity: root.enabled ? 1 : 0.5
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                }
                StyledText {
                    Layout.fillWidth: true
                    visible: text.length > 0
                    text: root.subtitle
                    textFormat: Text.PlainText
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    color: Appearance.colors.colOnSurfaceVariant
                    opacity: root.enabled ? 1 : 0.5
                    wrapMode: Text.Wrap
                    maximumLineCount: 4
                    elide: Text.ElideRight
                }
            }
            RowLayout {
                id: controlRow
                Layout.fillWidth: false
                spacing: 6
            }
            MaterialSymbol {
                visible: root.arrowSpace
                opacity: root.clickable ? 1 : 0
                text: Translation.rightToLeft ? "chevron_left" : "chevron_right"
                iconSize: 20
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        ColumnLayout {
            id: belowColumn
            visible: children.length > 0
            Layout.fillWidth: true
            Layout.leftMargin: 16
            Layout.rightMargin: 16
            // What it has may be hidden
            Layout.bottomMargin: implicitHeight > 0 ? 14 : 0
            spacing: 8
        }
    }
}
