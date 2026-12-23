import QtQuick
import QtQuick.Effects
import qs.modules.common

/** Image with round corners that fills its place. */
Item {
    id: root
    property alias source: image.source
    property real radius: Appearance.rounding.small - 5

    Rectangle {
        anchors.fill: parent
        radius: root.radius
        color: Appearance.colors.colLayer2
    }
    Image {
        id: image
        anchors.fill: parent
        visible: false
        asynchronous: true
        fillMode: Image.PreserveAspectCrop
        sourceSize.height: 2 * root.height
    }
    Rectangle {
        id: mask
        anchors.fill: parent
        radius: root.radius
        visible: false
        layer.enabled: true
    }
    MultiEffect {
        anchors.fill: parent
        source: image
        visible: image.status === Image.Ready
        maskEnabled: true
        maskSource: mask
        maskThresholdMin: 0.5
        maskSpreadAtMin: 1
    }
}
