import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

/**
 * Dialog over the window. Whoever creates it opens it, and it is destroyed on closing.
 */
Popup {
    id: root
    property string title: ""
    property string text: ""
    property real wide: 420
    default property alias content: column.data
    property alias buttons: buttonRow.data

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: Math.min(wide, (parent?.width ?? wide) - 32)
    height: Math.min(implicitHeight, (parent?.height ?? 600) - 32)
    modal: true
    focus: true
    padding: 24
    closePolicy: Popup.CloseOnEscape
    onClosed: destroy()
    // Another dialog that was closing meanwhile has given the focus back to the window
    onOpened: forceActiveFocus()

    Overlay.modal: Rectangle {
        color: Appearance.colors.colScrim
        Behavior on opacity {
            NumberAnimation { duration: 120 }
        }
    }

    enter: Transition {
        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 140; easing.type: Easing.OutCubic }
        NumberAnimation { property: "scale"; from: 0.97; to: 1; duration: 180; easing.type: Easing.OutCubic }
    }
    exit: Transition {
        NumberAnimation { property: "opacity"; from: 1; to: 0; duration: 90 }
    }

    background: Rectangle {
        radius: Appearance.rounding.large
        color: Appearance.m3colors.m3surfaceContainerHigh
        StyledRectangularShadow {
            target: parent
            z: -1
        }
    }

    contentItem: ColumnLayout {
        spacing: 16
        // Said when the keyboard comes in. All in the name: Orca repeats the description of a dialog.
        Accessible.role: Accessible.Dialog
        Accessible.name: [root.title, root.text].filter(t => t.length > 0).join("\n")
        WindowDialogTitle {
            Layout.fillWidth: true
            visible: root.title !== ""
            text: root.title
            textFormat: Text.PlainText
        }
        WindowDialogParagraph {
            Layout.fillWidth: true
            visible: root.text !== ""
            text: root.text
            textFormat: Text.PlainText
            wrapMode: Text.WrapAtWordBoundaryOrAnywhere
        }
        ColumnLayout {
            id: column
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: children.length > 0
            spacing: 12
        }
        Flow { // In a narrow window they go in two rows
            id: buttonRow
            Layout.fillWidth: true
            Layout.topMargin: 4
            layoutDirection: Qt.RightToLeft // The first one written is the main one
            spacing: 8
        }
    }
}
