pragma ComponentBehavior: Bound
import QtQuick
import Quickshell
import Quickshell.Io
import qs.modules.common
import qs.modules.common.widgets

/**
 * Map of the time zones. The outlines are from Natural Earth (public domain), in a plane of 1000 × 392
 * from 84° N to 57° S, with one path for each country.
 */
Rectangle {
    id: root

    property var zones: []
    property var zone: null
    signal chosen(string key)

    readonly property real unit: width / 1000
    property var countries: ({})
    property var hovered: null

    radius: Appearance.rounding.normal
    color: Appearance.colors.colLayer1
    clip: true

    function px(lon) { return (lon + 180) / 0.36 * root.unit; }
    function py(lat) { return (84 - lat) / 0.36 * root.unit; }
    function nearest(x, y) {
        let best = null, distance = Infinity;
        for (const z of root.zones) {
            const d = (root.px(z.lon) - x) ** 2 + (root.py(z.lat) - y) ** 2;
            if (d < distance) {
                distance = d;
                best = z;
            }
        }
        return best;
    }

    FileView {
        path: Quickshell.shellPath("modules/instalador/world.json")
        onLoaded: root.countries = JSON.parse(text())
    }

    // As images: Shape takes minutes with outlines this long
    function hex(c) { // In SVG, alpha goes last
        return Qt.rgba(c.r, c.g, c.b, 1).toString();
    }
    component Layer: Image {
        property string path: ""
        property color fill
        anchors.fill: parent
        asynchronous: true
        sourceSize: Qt.size(Math.round(root.width) * Screen.devicePixelRatio, Math.round(root.height) * Screen.devicePixelRatio)
        source: path === "" || root.width === 0 ? "" : "data:image/svg+xml;utf8," + encodeURIComponent(
            `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 392"><path d="${path}" fill="${root.hex(fill)}" fill-opacity="${fill.a}" stroke="${root.hex(Appearance.colors.colLayer1)}" stroke-width="0.7" stroke-linejoin="round"/></svg>`)
    }
    Layer {
        path: Object.values(root.countries).join("")
        fill: Appearance.colors.colSecondaryContainer
    }
    Layer {
        path: root.countries[root.zone?.country ?? ""] ?? ""
        fill: Appearance.colors.colPrimary
    }

    component Pin: Item {
        id: pin
        required property var place
        property bool strong: false
        visible: place !== null
        x: root.px(place?.lon ?? 0)
        y: root.py(place?.lat ?? 0)
        Rectangle {
            anchors.centerIn: parent
            width: pin.strong ? 14 : 8
            height: width
            radius: width / 2
            color: pin.strong ? Appearance.colors.colOnPrimary : Appearance.colors.colOnSurface
            border.width: pin.strong ? 4 : 0
            border.color: Appearance.colors.colPrimaryContainer
        }
        Rectangle {
            readonly property real wanted: -width / 2
            x: Math.max(6 - pin.x, Math.min(root.width - 6 - width - pin.x, wanted))
            y: pin.y > height + 16 ? -height - 11 : 11
            width: label.implicitWidth + 16
            height: label.implicitHeight + 6
            radius: Appearance.rounding.verysmall
            color: Appearance.colors.colTooltip
            StyledText {
                id: label
                anchors.centerIn: parent
                text: Setup.cityName(pin.place?.key ?? "").split(" / ").pop()
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnTooltip
            }
        }
    }
    Pin {
        place: root.zone
        strong: true
    }
    Pin {
        place: root.hovered?.key !== root.zone?.key ? root.hovered : null
    }

    MouseArea {
        anchors.fill: parent
        hoverEnabled: true
        cursorShape: Qt.PointingHandCursor
        onPositionChanged: mouse => root.hovered = root.nearest(mouse.x, mouse.y)
        onExited: root.hovered = null
        onClicked: mouse => {
            const z = root.nearest(mouse.x, mouse.y);
            if (z)
                root.chosen(z.key);
        }
    }
}
