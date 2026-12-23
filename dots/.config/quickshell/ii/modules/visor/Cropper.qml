pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** Frame to choose a part of the picture, which is drawn below in `area`. */
FocusScope {
    id: root
    property rect area
    property size pixels
    /** In pixels of the picture. */
    property real px: 0
    property real py: 0
    property real pw: 1
    property real ph: 1
    /** Width by height; 0, any. */
    property real ratio: 0
    readonly property real factor: root.area.width / Math.max(1, root.pixels.width)
    readonly property real least: Math.min(16, root.pixels.width, root.pixels.height)

    signal accepted(var part)
    signal cancelled()

    function start() {
        root.ratio = 0;
        root.px = root.py = 0;
        root.pw = root.pixels.width;
        root.ph = root.pixels.height;
        root.forceActiveFocus();
    }
    function finish() {
        const x = Math.round(root.px), y = Math.round(root.py);
        root.accepted({
            x: x, y: y,
            w: Math.max(1, Math.min(Math.round(root.pw), root.pixels.width - x)),
            h: Math.max(1, Math.min(Math.round(root.ph), root.pixels.height - y))
        });
    }
    /** The largest one of that shape, around the same centre. */
    function shape(ratio: real) {
        root.ratio = ratio;
        if (ratio === 0) return;
        const W = root.pixels.width, H = root.pixels.height, cx = root.px + root.pw / 2, cy = root.py + root.ph / 2;
        const w = Math.min(W, H * ratio), h = w / ratio;
        root.pw = w;
        root.ph = h;
        root.px = Math.max(0, Math.min(W - w, cx - w / 2));
        root.py = Math.max(0, Math.min(H - h, cy - h / 2));
    }
    /** Moves the sides that `dx` and `dy` name (-1, 0, 1); the opposite ones stay. */
    function resize(sx: int, sy: int, x: real, y: real) {
        const W = root.pixels.width, H = root.pixels.height;
        let l = root.px, t = root.py, r = l + root.pw, b = t + root.ph;
        if (sx < 0) l = Math.max(0, Math.min(r - root.least, x));
        if (sx > 0) r = Math.min(W, Math.max(l + root.least, x));
        if (sy < 0) t = Math.max(0, Math.min(b - root.least, y));
        if (sy > 0) b = Math.min(H, Math.max(t + root.least, y));
        if (root.ratio > 0) {
            let w = r - l, h = b - t;
            if (sy === 0) h = w / root.ratio;
            else if (sx === 0) w = h * root.ratio;
            else if (w / h > root.ratio) w = h * root.ratio;
            else h = w / root.ratio;
            const most = Math.min(1, (sx < 0 ? r : W - l) / w, (sy < 0 ? b : H - t) / h);
            w *= most;
            h *= most;
            if (sx < 0) l = r - w;
            if (sy < 0) t = b - h;
            r = l + w;
            b = t + h;
        }
        root.px = l;
        root.py = t;
        root.pw = r - l;
        root.ph = b - t;
    }
    function move(x: real, y: real) {
        root.px = Math.max(0, Math.min(root.pixels.width - root.pw, x));
        root.py = Math.max(0, Math.min(root.pixels.height - root.ph, y));
    }

    Keys.onPressed: event => {
        const step = Math.max(1, Math.round(root.pixels.width / 100));
        const dx = event.key === Qt.Key_Left ? -step : event.key === Qt.Key_Right ? step : 0;
        const dy = event.key === Qt.Key_Up ? -step : event.key === Qt.Key_Down ? step : 0;
        if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) root.finish();
        else if (dx === 0 && dy === 0) return;
        else if (event.modifiers & Qt.ShiftModifier) root.resize(Math.abs(Math.sign(dx)), Math.abs(Math.sign(dy)), root.px + root.pw + dx, root.py + root.ph + dy);
        else root.move(root.px + dx, root.py + dy);
        event.accepted = true;
    }

    readonly property rect frame: Qt.rect(root.area.x + root.px * root.factor, root.area.y + root.py * root.factor, root.pw * root.factor, root.ph * root.factor)

    component Shade: Rectangle {
        color: ColorUtils.transparentize(Appearance.m3colors.m3scrim, 0.4)
    }
    Shade { x: root.area.x; y: root.area.y; width: root.area.width; height: root.frame.y - root.area.y }
    Shade { x: root.area.x; y: root.frame.y + root.frame.height; width: root.area.width; height: root.area.y + root.area.height - y }
    Shade { x: root.area.x; y: root.frame.y; width: root.frame.x - root.area.x; height: root.frame.height }
    Shade { x: root.frame.x + root.frame.width; y: root.frame.y; width: root.area.x + root.area.width - x; height: root.frame.height }

    Rectangle {
        x: root.frame.x
        y: root.frame.y
        width: root.frame.width
        height: root.frame.height
        color: "transparent"
        border.width: 2
        border.color: "white"
        Repeater { // Thirds
            model: 4
            Rectangle {
                required property int index
                readonly property bool upright: index < 2
                x: upright ? parent.width * (index + 1) / 3 : 0
                y: upright ? 0 : parent.height * (index - 1) / 3
                width: upright ? 1 : parent.width
                height: upright ? parent.height : 1
                color: "white"
                opacity: 0.35
            }
        }
        MouseArea {
            anchors.fill: parent
            cursorShape: Qt.SizeAllCursor
            property point from
            property point was
            onPressed: event => {
                from = mapToItem(root, event.x, event.y);
                was = Qt.point(root.px, root.py);
            }
            onPositionChanged: event => {
                const now = mapToItem(root, event.x, event.y);
                root.move(was.x + (now.x - from.x) / root.factor, was.y + (now.y - from.y) / root.factor);
            }
        }
    }
    Repeater {
        model: [[-1, -1], [0, -1], [1, -1], [-1, 0], [1, 0], [-1, 1], [0, 1], [1, 1]]
        Item {
            id: grip
            required property var modelData
            readonly property int sx: modelData[0]
            readonly property int sy: modelData[1]
            readonly property bool corner: sx !== 0 && sy !== 0
            x: root.frame.x + root.frame.width * (sx + 1) / 2 - width / 2
            y: root.frame.y + root.frame.height * (sy + 1) / 2 - height / 2
            width: 32
            height: 32
            Rectangle {
                anchors.centerIn: parent
                width: grip.corner ? 16 : grip.sx === 0 ? 28 : 6
                height: grip.corner ? 16 : grip.sx === 0 ? 6 : 28
                radius: Math.min(width, height) / 2
                color: "white"
                border.width: 1
                border.color: Qt.rgba(0, 0, 0, 0.4)
            }
            MouseArea {
                anchors.fill: parent
                cursorShape: grip.sx === 0 ? Qt.SizeVerCursor : grip.sy === 0 ? Qt.SizeHorCursor : grip.sx === grip.sy ? Qt.SizeFDiagCursor : Qt.SizeBDiagCursor
                onPositionChanged: event => {
                    const now = mapToItem(root, event.x, event.y);
                    root.resize(grip.sx, grip.sy, (now.x - root.area.x) / root.factor, (now.y - root.area.y) / root.factor);
                }
            }
        }
    }

    Rectangle {
        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 12 }
        implicitWidth: row.implicitWidth + 16
        implicitHeight: 52
        radius: height / 2
        color: Appearance.colors.colSurfaceContainerHighest
        RowLayout {
            id: row
            anchors.centerIn: parent
            spacing: 4
            Repeater {
                model: [[Translation.tr("Free"), 0], ["1:1", 1], ["4:3", 4 / 3], ["3:4", 3 / 4], ["16:9", 16 / 9]]
                SettingButton {
                    id: option
                    required property var modelData
                    readonly property bool chosen: root.ratio === modelData[1]
                    visible: root.width > 560 || chosen || modelData[1] <= 1
                    buttonText: modelData[0]
                    implicitWidth: implicitContentWidth + 24
                    colBackground: chosen ? Appearance.colors.colSecondaryContainer : "transparent"
                    colText: chosen ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnSurface
                    onClicked: root.shape(modelData[1])
                }
            }
            StyledText {
                visible: root.width > 720
                Layout.leftMargin: 10
                Layout.rightMargin: 10
                text: `${Math.round(root.pw)} × ${Math.round(root.ph)}`
                font.features: ({ "tnum": 1 })
                color: Appearance.colors.colOnSurfaceVariant
            }
            SettingButton { colBackground: "transparent"; colText: Appearance.colors.colOnSurface; buttonText: Translation.tr("Cancel"); onClicked: root.cancelled() }
            SettingButton { primary: true; buttonText: Translation.tr("Crop"); onClicked: root.finish() }
        }
    }
}
