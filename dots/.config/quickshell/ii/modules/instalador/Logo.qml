import QtQuick
import QtQuick.Shapes
import qs.modules.common

/** The spark of Umbra, in the colour of the theme. */
Shape {
    id: root
    property real size: 28
    property color color: Appearance.colors.colPrimary
    implicitWidth: size
    implicitHeight: size
    preferredRendererType: Shape.CurveRenderer
    ShapePath {
        scale: Qt.size(root.size / 24, root.size / 24)
        strokeWidth: -1
        fillColor: root.color
        PathSvg { path: "M12 1C13 7.5 16.5 11 23 12C16.5 13 13 16.5 12 23C11 16.5 7.5 13 1 12C7.5 11 11 7.5 12 1Z" }
    }
}
