import QtQuick
import qs.modules.common

/** A QR code from its rows of ones and zeros. */
Rectangle {
    id: root
    property var rows: []

    implicitWidth: 220
    implicitHeight: 220
    radius: Appearance.rounding.small
    // A code is read in black on white, also with the dark theme.
    color: "white"

    Canvas {
        id: canvas
        anchors.fill: parent
        anchors.margins: 14
        readonly property var rows: root.rows
        onRowsChanged: requestPaint()
        onPaint: {
            const c = getContext("2d");
            c.reset();
            if (rows.length === 0) return;
            c.fillStyle = "black";
            const size = width / rows.length;
            rows.forEach((row, y) => [...row].forEach((dot, x) => {
                if (dot === "1" || dot === "#") c.fillRect(Math.floor(x * size), Math.floor(y * size), Math.ceil(size), Math.ceil(size));
            }));
        }
    }
}
