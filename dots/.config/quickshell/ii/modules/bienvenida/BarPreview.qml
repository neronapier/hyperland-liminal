pragma ComponentBehavior: Bound
import QtQuick
import qs.modules.common
import qs.modules.common.widgets

/** The screen in small, with the bar at `side` (top, left, bottom, right) and in `style` (as `bar.cornerStyle`). */
Item {
    id: root
    property string side: "top"
    property int style: 0
    property alias wallpaper: picture.source
    readonly property bool vertical: side === "left" || side === "right"
    readonly property bool floating: style === 1
    readonly property int thickness: 11
    readonly property int gap: floating ? 4 : 0

    Picture {
        id: picture
        anchors.fill: parent
    }
    Rectangle {
        id: bar
        x: root.side === "right" ? root.width - width - root.gap : root.gap
        y: root.side === "bottom" ? root.height - height - root.gap : root.gap
        width: root.vertical ? root.thickness : root.width - 2 * root.gap
        height: root.vertical ? root.height - 2 * root.gap : root.thickness
        color: Appearance.m3colors.m3background
        radius: root.floating ? 5 : 0
        topLeftRadius: radius || (root.side === "top" || root.side === "left" ? picture.radius : 0)
        topRightRadius: radius || (root.side === "top" || root.side === "right" ? picture.radius : 0)
        bottomLeftRadius: radius || (root.side === "bottom" || root.side === "left" ? picture.radius : 0)
        bottomRightRadius: radius || (root.side === "bottom" || root.side === "right" ? picture.radius : 0)

        Grid {
            anchors.centerIn: parent
            columns: root.vertical ? 1 : 5
            spacing: 4
            Repeater {
                model: 5
                Rectangle {
                    required property int index
                    width: 4
                    height: 4
                    radius: 2
                    color: index === 0 ? Appearance.colors.colPrimary : Appearance.colors.colOutline
                }
            }
        }
    }
    Repeater { // The corners the bar draws on the screen
        model: root.style === 0 ? 2 : 0
        RoundCorner {
            required property int index
            readonly property bool second: index === 1
            implicitSize: 9
            color: bar.color
            x: root.side === "left" ? bar.width : root.side === "right" ? bar.x - width : second ? root.width - width : 0
            y: root.side === "top" ? bar.height : root.side === "bottom" ? bar.y - height : second ? root.height - height : 0
            corner: ({
                top: [RoundCorner.CornerEnum.TopLeft, RoundCorner.CornerEnum.TopRight],
                bottom: [RoundCorner.CornerEnum.BottomLeft, RoundCorner.CornerEnum.BottomRight],
                left: [RoundCorner.CornerEnum.TopLeft, RoundCorner.CornerEnum.BottomLeft],
                right: [RoundCorner.CornerEnum.TopRight, RoundCorner.CornerEnum.BottomRight]
            })[root.side][index]
        }
    }
}
