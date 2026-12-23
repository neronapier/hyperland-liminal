import QtQuick

Text {
    property real size: 22
    property real fill: 0
    font { family: "Material Symbols Rounded"; pixelSize: size; variableAxes: ({ "FILL": fill, "opsz": 24 }) }
    renderType: Text.NativeRendering
    horizontalAlignment: Text.AlignHCenter
    verticalAlignment: Text.AlignVCenter
}
