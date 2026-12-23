import QtQuick
import QtQuick.Shapes
import qs.modules.common

/** The door of Liminal OS (packages/liminal-os/marca/liminal-symbolic.svg), in the colour of the theme. */
Shape {
    id: root
    property real size: 28
    property color color: Appearance.colors.colPrimary
    implicitWidth: size
    implicitHeight: size
    preferredRendererType: Shape.CurveRenderer
    ShapePath {
        scale: Qt.size(root.size / 64, root.size / 64)
        strokeWidth: -1
        fillColor: root.color
        PathSvg { path: "M12 40V16a12 12 0 0 1 24 0v24zM12 44h24l16 16H28z" }
    }
}
