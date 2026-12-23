pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import QtQuick.Window
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/**
 * One picture that can be enlarged, turned and cropped. Nothing is written: `turn`, `mirrored` and `crop` say
 * what has been done, in the order in which `liminal view save` repeats it on the file.
 */
Item {
    id: root
    property url source
    property int turn: 0
    property bool mirrored: false
    /** {x, y, w, h} in pixels of the picture as it is seen before cropping. */
    property var crop: null
    readonly property bool changed: turn !== 0 || mirrored || crop !== null
    property bool cropping: false

    readonly property bool animated: /\.(gif|webp)$/i.test(root.source)
    readonly property bool drawing: /\.svgz?$/i.test(root.source)
    /** Its real size, if what is seen is a smaller version. */
    property var whole: null
    readonly property Item picture: loader.item
    readonly property bool ready: root.picture?.status === Image.Ready
    /** It is an animation. */
    readonly property bool moves: root.animated && (root.picture?.frameCount ?? 1) > 1
    readonly property real fullWidth: !root.ready ? 0 : root.whole?.width ?? root.picture.implicitWidth
    readonly property real fullHeight: !root.ready ? 0 : root.whole?.height ?? root.picture.implicitHeight
    readonly property bool sideways: root.turn % 180 !== 0
    readonly property real turnedWidth: root.sideways ? root.fullHeight : root.fullWidth
    readonly property real turnedHeight: root.sideways ? root.fullWidth : root.fullHeight
    readonly property int shownWidth: root.crop?.w ?? root.turnedWidth
    readonly property int shownHeight: root.crop?.h ?? root.turnedHeight

    signal swiped(int by)
    signal doubleClicked()

    // ---- size

    /** 0: as large as it fits. */
    property real zoom: 0
    readonly property bool fitted: root.zoom === 0
    readonly property real pixel: 1 / Screen.devicePixelRatio
    readonly property real fitScale: root.shownWidth > 0 ? Math.min(root.pixel, (root.width - (root.cropping ? 48 : 0)) / root.shownWidth, (root.height - (root.cropping ? 120 : 0)) / root.shownHeight) : 1
    readonly property real factor: root.zoom || root.fitScale
    readonly property real percent: root.factor / root.pixel * 100

    function fit() {
        root.zoom = 0;
    }
    function actual() {
        root.zoomTo(root.pixel, root.width / 2, root.height / 2);
    }
    function zoomBy(by: real) {
        root.zoomTo(root.factor * by, root.width / 2, root.height / 2);
    }
    /** What is under that point stays there. */
    function zoomTo(factor: real, x: real, y: real) {
        if (!root.ready || root.cropping) return;
        const before = root.factor;
        const px = (flick.contentX + x - canvas.x) / before, py = (flick.contentY + y - canvas.y) / before;
        const next = Math.max(Math.min(root.fitScale, root.pixel) * 0.5, Math.min(factor, root.pixel * 32));
        root.zoom = Math.abs(next - root.fitScale) < root.fitScale * 0.01 ? 0 : next;
        flick.contentX = Math.max(0, Math.min(flick.contentWidth - flick.width, px * root.factor + canvas.x - x));
        flick.contentY = Math.max(0, Math.min(flick.contentHeight - flick.height, py * root.factor + canvas.y - y));
    }

    // ---- changes

    function restore() {
        root.turn = 0;
        root.mirrored = false;
        root.crop = null;
        root.cropping = false;
        root.zoom = 0;
    }
    onSourceChanged: {
        root.whole = null;
        root.restore();
    }
    SystemCommand { id: measure }

    function reload() {
        loader.active = false;
        loader.active = true;
    }
    function rotate(by: int) {
        const c = root.crop, w = root.turnedWidth, h = root.turnedHeight;
        if (c) root.crop = by === 90 ? { x: h - c.y - c.h, y: c.x, w: c.h, h: c.w } : { x: c.y, y: w - c.x - c.w, w: c.h, h: c.w };
        // On the file it turns before being mirrored.
        root.turn = (root.turn + (root.mirrored ? 360 - by : by)) % 360;
        root.zoom = 0;
    }
    function mirror() {
        const c = root.crop;
        if (c) root.crop = { x: root.turnedWidth - c.x - c.w, y: c.y, w: c.w, h: c.h };
        root.mirrored = !root.mirrored;
    }
    function startCrop() {
        if (!root.ready) return;
        root.zoom = 0;
        cropper.start();
        root.cropping = true;
    }

    Flickable {
        id: flick
        anchors.fill: parent
        contentWidth: Math.max(width, canvas.width)
        contentHeight: Math.max(height, canvas.height)
        interactive: !root.cropping && (contentWidth > width || contentHeight > height)
        boundsBehavior: Flickable.StopAtBounds
        clip: true

        Item {
            id: canvas
            x: Math.max(0, (flick.width - width) / 2)
            y: Math.max(0, (flick.height - height - (root.cropping ? 56 : 0)) / 2)
            width: root.shownWidth * root.factor
            height: root.shownHeight * root.factor
            clip: root.crop !== null

            Item {
                x: -(root.crop?.x ?? 0) * root.factor
                y: -(root.crop?.y ?? 0) * root.factor
                width: root.turnedWidth * root.factor
                height: root.turnedHeight * root.factor
                transform: Scale {
                    origin.x: root.turnedWidth * root.factor / 2
                    xScale: root.mirrored ? -1 : 1
                }
                Loader {
                    id: loader
                    anchors.centerIn: parent
                    rotation: root.turn
                    sourceComponent: root.animated ? animation : still
                }
            }
        }
        Component {
            id: still
            Image {
                width: root.fullWidth * root.factor
                height: root.fullHeight * root.factor
                source: root.source
                asynchronous: true
                cache: false
                autoTransform: true
                smooth: root.percent < 400
                mipmap: true
                sourceSize: root.drawing ? Qt.size(2048, 2048) : root.whole ? Qt.size(8192, 8192) : undefined
                // A huge one does not open as it is, but it does made smaller.
                onStatusChanged: if (status === Image.Error && !root.drawing && !root.whole && !measure.busy) measure.ask(["liminal", "view", "size", "--", root.source.toString()], "", size => root.whole = size)
                fillMode: Image.PreserveAspectFit
            }
        }
        Component {
            id: animation
            AnimatedImage {
                width: root.fullWidth * root.factor
                height: root.fullHeight * root.factor
                source: root.source
                asynchronous: true
                cache: false
                autoTransform: true
                playing: root.visible
                mipmap: true
            }
        }
    }

    MouseArea {
        anchors.fill: parent
        enabled: !root.cropping
        acceptedButtons: Qt.LeftButton | Qt.BackButton | Qt.ForwardButton
        propagateComposedEvents: true
        cursorShape: !flick.interactive ? Qt.ArrowCursor : flick.dragging ? Qt.ClosedHandCursor : Qt.OpenHandCursor
        onPressed: event => {
            if (event.button === Qt.BackButton) root.swiped(-1);
            else if (event.button === Qt.ForwardButton) root.swiped(1);
            else event.accepted = !flick.interactive;
        }
        onDoubleClicked: root.doubleClicked()
        onWheel: event => {
            const step = event.angleDelta.y;
            if (step !== 0) root.zoomTo(root.factor * Math.pow(1.0015, step), event.x, event.y);
        }
    }
    PinchHandler {
        enabled: !root.cropping
        target: null
        onScaleChanged: delta => root.zoomTo(root.factor * delta, centroid.position.x, centroid.position.y)
    }

    MaterialLoadingIndicator {
        anchors.centerIn: parent
        visible: late.done && root.picture?.status === Image.Loading
        loading: visible
        Timer {
            id: late
            property bool done: false
            interval: 250
            running: root.picture?.status === Image.Loading
            onRunningChanged: if (running) done = false
            onTriggered: done = true
        }
    }
    PagePlaceholder {
        shown: root.picture?.status === Image.Error && !measure.busy
        icon: "broken_image"
        title: Translation.tr("This image cannot be shown")
        description: Translation.tr("The file is damaged, or it is not an image")
    }

    Cropper {
        id: cropper
        anchors.fill: parent
        visible: root.cropping
        area: Qt.rect(canvas.x, canvas.y, canvas.width, canvas.height)
        pixels: Qt.size(root.shownWidth, root.shownHeight)
        onCancelled: root.cropping = false
        onAccepted: part => {
            const old = root.crop;
            const all = part.w === root.shownWidth && part.h === root.shownHeight;
            if (!all) root.crop = { x: part.x + (old?.x ?? 0), y: part.y + (old?.y ?? 0), w: part.w, h: part.h };
            root.cropping = false;
        }
    }
}
