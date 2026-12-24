import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

/** A message in the page: an error, or something that has to be known before changing anything. */
Rectangle {
    id: root
    property string text
    property bool error: false
    property string icon: root.error ? "error" : "info"
    default property alias buttons: buttonRow.data
    readonly property color colText: root.error ? Appearance.colors.colOnErrorContainer : Appearance.colors.colOnSecondaryContainer

    Layout.fillWidth: true
    visible: root.text.length > 0
    implicitHeight: layout.implicitHeight + 20
    radius: Appearance.rounding.normal
    color: root.error ? Appearance.colors.colErrorContainer : Appearance.colors.colSecondaryContainer
    Accessible.role: Accessible.AlertMessage
    Accessible.name: root.text
    // Nothing takes the keyboard to it
    onTextChanged: if (root.error && root.text.length > 0) root.Accessible.announce(root.text, Accessible.Assertive)

    RowLayout {
        id: layout
        anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; leftMargin: 16; rightMargin: 10 }
        spacing: 12
        MaterialSymbol {
            text: root.icon
            iconSize: 22
            color: root.colText
        }
        StyledText {
            Layout.fillWidth: true
            Layout.topMargin: 4
            Layout.bottomMargin: 4
            text: root.text
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: root.colText
        }
        RowLayout {
            id: buttonRow
            Layout.fillWidth: false
            spacing: 6
        }
    }
}
