pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * The partitions of a disk to scale, and below what each one is. With `pickable`, they can be chosen here;
 * with `divided`, the edge after that partition is dragged to share the space.
 */
ColumnLayout {
    id: root

    property var parts: []
    property string label: ""
    property real labelWidth: 0
    property var pickable: null // p => bool
    property var picked: null // p => bool
    property string divided: ""
    signal chose(var part)
    signal divide(real bytes)

    readonly property real edge: 2
    readonly property real smallest: 10
    /** Widths to scale, but none so narrow that it can't be seen. */
    readonly property var widths: {
        const n = root.parts.length;
        if (n === 0)
            return [];
        const room = bar.width - root.edge * (n - 1);
        const least = Math.min(root.smallest, room / n);
        const small = new Set();
        let scale = 0;
        for (let again = true; again;) {
            again = false;
            const total = root.parts.reduce((sum, p, i) => sum + (small.has(i) ? 0 : p.size), 0);
            scale = (room - small.size * least) / Math.max(1, total);
            root.parts.forEach((p, i) => {
                if (!small.has(i) && p.size * scale < least) {
                    small.add(i);
                    again = true;
                }
            });
        }
        return root.parts.map((p, i) => small.has(i) ? least : p.size * scale);
    }
    function offset(i) {
        return root.widths.slice(0, i).reduce((a, b) => a + b + root.edge, 0);
    }

    spacing: 6

    RowLayout {
        spacing: 0
        StyledText {
            visible: root.label !== ""
            Layout.preferredWidth: root.labelWidth
            text: root.label
            color: Appearance.colors.colOnSurface
        }
        Item {
            id: bar
            Layout.fillWidth: true
            implicitHeight: 28

            Repeater {
                model: root.parts.length
                delegate: Rectangle {
                    id: segment
                    required property int index
                    readonly property var part: root.parts[index] ?? ({ path: "", fs: "", size: 0 })
                    readonly property bool can: root.pickable !== null && root.pickable(part)
                    readonly property bool on: root.picked !== null && root.picked(part)
                    readonly property real big: Appearance.rounding.verysmall
                    x: root.offset(index)
                    width: root.widths[index] ?? 0
                    height: bar.height
                    topLeftRadius: index === 0 ? big : 2
                    bottomLeftRadius: topLeftRadius
                    topRightRadius: index === root.parts.length - 1 ? big : 2
                    bottomRightRadius: topRightRadius
                    color: Setup.partColor(part)
                    opacity: root.pickable !== null && !can ? 0.4 : 1
                    border.width: on ? 3 : part.fs === "free" ? 1 : 0
                    border.color: on ? Appearance.colors.colOnSurface : Appearance.colors.colOutline
                    MouseArea {
                        id: hover
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: segment.can ? Qt.PointingHandCursor : Qt.ArrowCursor
                        onClicked: if (segment.can) root.chose(segment.part)
                    }
                    StyledToolTip {
                        extraVisibleCondition: false
                        alternativeVisibleCondition: hover.containsMouse && !handle.busy
                        text: `${Setup.partName(segment.part)} · ${Setup.size(segment.part.size)}` + (root.pickable !== null && !segment.can && segment.part.why && Setup.mode === "parallel" ? `\n${segment.part.why}` : "")
                    }
                }
            }

            Item { // Edge that is dragged
                id: handle
                readonly property int at: root.divided ? root.parts.findIndex(p => p.path === root.divided) : -1
                readonly property int mine: root.parts.findIndex(p => p.new && p.mount === "/")
                readonly property bool busy: drag.pressed
                property real step: 0
                visible: at >= 0 && mine >= 0
                x: at >= 0 ? root.offset(at) + (root.widths[at] ?? 0) + root.edge / 2 : 0
                height: bar.height
                activeFocusOnTab: visible
                Accessible.role: Accessible.Slider
                Accessible.name: Translation.tr("Division between the two systems")
                Keys.onLeftPressed: root.divide(root.parts[at].size - Setup.gib)
                Keys.onRightPressed: root.divide(root.parts[at].size + Setup.gib)

                Rectangle {
                    anchors.centerIn: parent
                    width: drag.pressed || drag.containsMouse ? 12 : 10
                    height: bar.height + 12
                    radius: width / 2
                    color: Appearance.colors.colOnSurface
                    border.width: 2
                    border.color: Appearance.m3colors.m3background
                    Rectangle {
                        anchors.centerIn: parent
                        width: 2
                        height: 12
                        radius: 1
                        color: Appearance.m3colors.m3background
                    }
                    FocusRing { target: handle; radius: width / 2 }
                }
                MouseArea {
                    id: drag
                    property real from: 0
                    property real size: 0
                    property real scale: 1
                    anchors.centerIn: parent
                    width: 28
                    height: bar.height + 16
                    hoverEnabled: true
                    preventStealing: true
                    cursorShape: Qt.SplitHCursor
                    onPressed: mouse => {
                        from = mapToItem(bar, mouse.x, 0).x;
                        size = root.parts[handle.at].size;
                        scale = (size + root.parts[handle.mine].size) / (root.widths[handle.at] + root.widths[handle.mine]);
                        handle.forceActiveFocus(Qt.MouseFocusReason);
                    }
                    onPositionChanged: mouse => {
                        if (pressed)
                            root.divide(size + (mapToItem(bar, mouse.x, 0).x - from) * scale);
                    }
                }
            }
        }
    }

    ListView { // Legend
        id: legend
        Layout.fillWidth: true
        Layout.leftMargin: root.label !== "" ? root.labelWidth : 0
        implicitHeight: 40
        orientation: ListView.Horizontal
        boundsBehavior: Flickable.StopAtBounds
        interactive: contentWidth > width
        clip: true
        spacing: 6
        model: root.parts.length
        ScrollBar.horizontal: ScrollBar {
            policy: legend.contentWidth > legend.width ? ScrollBar.AlwaysOn : ScrollBar.AlwaysOff
            height: 4
            padding: 0
            contentItem: Rectangle { radius: 2; color: Appearance.colors.colOutline }
        }
        delegate: AbstractButton {
            id: entry
            required property int index
            readonly property var part: root.parts[index] ?? ({ path: "", fs: "", size: 0 })
            readonly property bool can: root.pickable !== null && root.pickable(part)
            readonly property bool on: root.picked !== null && root.picked(part)
            height: 38
            padding: 0
            leftPadding: root.pickable !== null ? 8 : 0
            rightPadding: root.pickable !== null ? 8 : 12
            focusPolicy: can ? Qt.StrongFocus : Qt.NoFocus
            activeFocusOnTab: can
            hoverEnabled: true
            opacity: root.pickable !== null && !can ? 0.6 : 1
            Accessible.role: can ? Accessible.RadioButton : Accessible.StaticText
            Accessible.name: `${name.text}, ${about.text}`
            onClicked: if (can) root.chose(part)
            onActiveFocusChanged: if (activeFocus) legend.positionViewAtIndex(index, ListView.Contain)
            background: Rectangle {
                radius: Appearance.rounding.verysmall
                color: entry.on ? Appearance.colors.colSecondaryContainer : entry.can && entry.hovered ? Appearance.colors.colLayer1Hover : "transparent"
                border.width: entry.visualFocus ? 2 : 0
                border.color: Appearance.colors.colPrimary
            }
            contentItem: RowLayout {
                spacing: 8
                Rectangle {
                    Layout.alignment: Qt.AlignTop
                    Layout.topMargin: 5
                    implicitWidth: 12
                    implicitHeight: 12
                    radius: 4
                    color: Setup.partColor(entry.part)
                    border.width: entry.part.fs === "free" ? 1 : 0
                    border.color: Appearance.colors.colOutline
                }
                ColumnLayout {
                    spacing: 0
                    StyledText {
                        id: name
                        Layout.maximumWidth: 190
                        text: Setup.partName(entry.part)
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        font.pixelSize: Appearance.font.pixelSize.smallie
                        color: Appearance.colors.colOnSurface
                    }
                    StyledText {
                        id: about
                        text: entry.part.fs === "free" ? Setup.size(entry.part.size) : `${Setup.size(entry.part.size)} ${Setup.fsName(entry.part.fs)}` + (entry.part.encrypt || entry.part.encrypted ? ` · ${Translation.tr("Encrypted")}` : "")
                        font.pixelSize: Appearance.font.pixelSize.smaller
                        color: Appearance.colors.colOnSurfaceVariant
                    }
                }
            }
        }
    }
}
