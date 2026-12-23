import QtQuick
import Quickshell.Widgets
import qs.modules.common
import qs.modules.common.widgets

/** Round photo of an account, or its initial. */
ClippingRectangle {
    id: root
    property string photo
    property string name
    property real size: 40
    // The service always uses the same file: it has to be read again after a change.
    property int version: 0
    implicitWidth: size
    implicitHeight: size
    radius: size / 2
    color: Appearance.colors.colPrimaryContainer
    StyledText {
        anchors.centerIn: parent
        visible: image.status !== Image.Ready
        text: root.name.trim().charAt(0).toUpperCase()
        font.pixelSize: root.size * 0.45
        color: Appearance.colors.colOnPrimaryContainer
    }
    Image {
        id: image
        anchors.fill: parent
        source: root.photo.length > 0 ? `file://${encodeURI(root.photo)}?${root.version}` : ""
        sourceSize: Qt.size(root.size * 2, root.size * 2)
        fillMode: Image.PreserveAspectCrop
        cache: false
        asynchronous: true
    }
}
