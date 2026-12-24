import QtQuick
import qs.modules.common
import qs.modules.common.widgets

/** The icon of a program; its initial, or a box if it is a package without a window. */
Item {
    id: root
    property string icon
    property string name
    property bool program: true
    property real size: 48
    implicitWidth: root.size
    implicitHeight: root.size

    Rectangle {
        anchors.fill: parent
        visible: image.status !== Image.Ready && (image.status !== Image.Loading || root.icon.startsWith("https://"))
        radius: root.size * 0.26
        color: Appearance.colors.colSecondaryContainer
        StyledText {
            anchors.centerIn: parent
            visible: root.program
            text: root.name.charAt(0).toUpperCase()
            font.family: Appearance.font.family.title
            font.pixelSize: root.size * 0.5
            color: Appearance.colors.colOnSecondaryContainer
        }
        MaterialSymbol {
            anchors.centerIn: parent
            visible: !root.program
            text: "deployed_code"
            iconSize: root.size * 0.55
            color: Appearance.colors.colOnSecondaryContainer
        }
    }
    Image {
        id: image
        anchors.fill: parent
        asynchronous: true
        source: root.icon.startsWith("https://") ? root.icon : root.icon.length > 0 ? `file://${encodeURI(root.icon)}` : ""
        sourceSize: Qt.size(root.size * 2, root.size * 2)
        fillMode: Image.PreserveAspectFit
        mipmap: true
    }
}
