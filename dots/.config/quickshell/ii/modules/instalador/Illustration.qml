import QtQuick
import qs.modules.common

/** The welcome drawing: a screen with a door ajar, and light coming through it. */
Item {
    id: root
    implicitWidth: 300
    implicitHeight: 196

    Rectangle { // Screen
        id: screen
        anchors.horizontalCenter: parent.horizontalCenter
        width: 256
        height: 164
        radius: 16
        color: Appearance.m3colors.m3surfaceVariant
        Rectangle {
            id: glass
            anchors.fill: parent
            anchors.margins: 8
            radius: 9
            clip: true
            color: Appearance.colors.colPrimaryContainer

            Rectangle { // Bar of Umbra
                x: 8; y: 7
                width: parent.width - 16
                height: 9
                radius: 4.5
                color: Appearance.colors.colLayer1
                Row {
                    anchors.centerIn: parent
                    spacing: 4
                    Repeater {
                        model: 5
                        Rectangle {
                            required property int index
                            width: index === 1 ? 12 : 4
                            height: 4
                            radius: 2
                            color: index === 1 ? Appearance.colors.colPrimary : Appearance.colors.colOnSurfaceVariant
                        }
                    }
                }
            }
            Canvas { // Light on the floor
                id: light
                anchors.fill: parent
                property color tint: Appearance.colors.colPrimary
                onTintChanged: requestPaint()
                onPaint: {
                    const c = getContext("2d");
                    c.reset();
                    const g = c.createLinearGradient(0, 122, 0, 148);
                    g.addColorStop(0, Qt.rgba(tint.r, tint.g, tint.b, 0.55));
                    g.addColorStop(1, Qt.rgba(tint.r, tint.g, tint.b, 0.05));
                    c.fillStyle = g;
                    c.beginPath();
                    c.moveTo(93, 122);
                    c.lineTo(147, 122);
                    c.lineTo(196, 148);
                    c.lineTo(66, 148);
                    c.closePath();
                    c.fill();
                }
            }
            Rectangle { // Doorway
                x: 91; y: 36
                width: 58
                height: 87
                topLeftRadius: 29
                topRightRadius: 29
                color: Appearance.colors.colPrimary
                Logo {
                    anchors.centerIn: parent
                    size: 26
                    color: Appearance.colors.colOnPrimary
                }
            }
            Rectangle { // Floor
                y: 122
                width: parent.width
                height: 1
                color: Appearance.colors.colOnPrimaryContainer
                opacity: 0.3
            }
        }
    }
    Rectangle { // Stand
        anchors.top: screen.bottom
        anchors.horizontalCenter: parent.horizontalCenter
        width: 44
        height: 20
        color: Appearance.colors.colOutlineVariant
    }
    Rectangle {
        anchors.bottom: parent.bottom
        anchors.horizontalCenter: parent.horizontalCenter
        width: 120
        height: 12
        radius: 6
        color: Appearance.m3colors.m3surfaceVariant
    }
}
