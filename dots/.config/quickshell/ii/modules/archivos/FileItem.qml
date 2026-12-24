import QtQuick
import QtQuick.Controls
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions

/**
 * A file in the view, either as a tile or as a row. The mouse is handled by FilesView.
 */
Item {
    id: root
    required property int index
    required property FilesTab tab
    required property bool grid
    property var columns: []
    property real iconSize: 96

    readonly property var row: (tab.rowsRevision, tab.order, tab.row(index))
    readonly property bool selected: (tab.selectionRevision, row !== null && tab.selection.has(row.i))
    readonly property bool isCurrent: tab.current === index
    readonly property bool renaming: row !== null && tab.renaming === row.i
    readonly property bool dimmed: row !== null && ((row.h ?? false) || FilesEngine.cut.has(row.u))
    property bool hovered: false
    property bool dropTarget: false
    property bool focusVisible: false

    /** Where something this wide goes when from the left it would be at `x`. */
    function side(x, width) {
        return Translation.rightToLeft ? root.width - x - width : x;
    }

    property var look: null
    readonly property string thumb: look?.thumb ?? row?.thumb ?? ""
    readonly property string kind: look?.k ?? row?.k ?? "file"
    readonly property string badge: row === null ? "" : row.b ? "link_off" : row.l ? "link" : ""

    Accessible.role: Accessible.ListItem
    Accessible.name: row?.n ?? ""
    Accessible.selectable: true
    Accessible.selected: selected

    signal renamed(string name)
    signal renameCancelled()

    onRowChanged: look = null

    Connections {
        target: FilesEngine
        function onLooked(uri, data) {
            if (uri !== root.row?.u) return;
            // Also in the row, so that it is there when scrolling back
            root.row.asked = true;
            if (data.thumb) root.row.thumb = data.thumb;
            if (data.count !== undefined) root.row.count = data.count;
            if (data.k) {
                root.row.k = data.k;
                root.row.m = data.m;
            }
            root.look = data;
        }
    }

    /** Whether this point is on the file itself and not on the space around it. */
    function hits(x, y) {
        const along = side(x, 0);
        if (!root.grid) return along <= nameArea.start + Math.min(nameArea.width, nameText.contentWidth + 12) && along >= 6;
        const inside = (item) => {
            const p = root.mapToItem(item, x, y);
            return p.x >= 0 && p.y >= 0 && p.x <= item.width && p.y <= item.height;
        };
        return inside(iconArea) || inside(label);
    }

    readonly property color textColor: selected ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnLayer1
    readonly property color subColor: selected ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colSubtext

    Rectangle {
        id: plate
        anchors.fill: parent
        anchors.margins: root.grid ? 3 : 0
        anchors.leftMargin: root.grid ? 3 : 6
        anchors.rightMargin: root.grid ? 3 : 6
        radius: root.grid ? Appearance.rounding.small : Appearance.rounding.verysmall
        color: root.dropTarget ? Appearance.colors.colPrimaryContainer
            : root.selected ? (root.hovered ? Appearance.colors.colSecondaryContainerHover : Appearance.colors.colSecondaryContainer)
            : root.hovered ? Appearance.colors.colLayer1Hover : "transparent"
        border.width: root.dropTarget || root.isCurrent && root.focusVisible ? 2 : 0
        border.color: Appearance.colors.colPrimary
    }

    Item {
        id: iconArea
        x: root.grid ? (root.width - width) / 2 : root.side(14, width)
        y: root.grid ? 10 : (root.height - height) / 2
        width: root.grid ? root.iconSize : root.iconSize
        height: root.iconSize
        opacity: root.dimmed ? 0.5 : 1

        FileIcon {
            anchors.centerIn: parent
            visible: thumbnail.status !== Image.Ready
            size: root.grid ? Math.min(parent.width, parent.height) * 0.92 : parent.height
            kind: root.kind
            name: root.row?.n ?? ""
            uri: root.row?.u ?? ""
            badge: root.badge
        }
        Image {
            id: thumbnail
            anchors.fill: parent
            asynchronous: true
            cache: false
            source: root.thumb
            fillMode: Image.PreserveAspectFit
            sourceSize: Qt.size(Math.ceil(width * Screen.devicePixelRatio), Math.ceil(height * Screen.devicePixelRatio))
            smooth: true
            Rectangle { // A white picture would get lost on a light background
                visible: thumbnail.status === Image.Ready
                anchors.centerIn: parent
                width: thumbnail.paintedWidth
                height: thumbnail.paintedHeight
                color: "transparent"
                radius: 3
                border.width: root.grid ? 1 : 0
                border.color: ColorUtils.applyAlpha(Appearance.colors.colOutline, 0.35)
            }
            Rectangle {
                visible: thumbnail.status === Image.Ready && root.kind === "video" && root.iconSize >= 40
                anchors.centerIn: parent
                width: Math.max(24, root.iconSize * 0.3)
                height: width
                radius: width / 2
                color: Appearance.colors.colScrim
                MaterialSymbol {
                    anchors.centerIn: parent
                    text: "play_arrow"
                    fill: 1
                    iconSize: parent.width * 0.7
                    color: "white"
                }
            }
        }
    }

    // Name of a tile
    Item {
        id: label
        visible: root.grid
        x: (root.width - width) / 2
        y: iconArea.y + iconArea.height + 6
        width: Math.min(root.width - 14, nameTile.contentWidth + 10)
        height: nameTile.contentHeight + 2
        StyledText {
            id: nameTile
            visible: !root.renaming
            x: (parent.width - width) / 2
            width: root.width - 18
            text: root.grid ? root.row?.n ?? "" : ""
            horizontalAlignment: Text.AlignHCenter
            verticalAlignment: Text.AlignTop
            wrapMode: Text.WrapAtWordBoundaryOrAnywhere
            maximumLineCount: 2
            elide: Text.ElideRight
            textFormat: Text.PlainText
            font.pixelSize: Appearance.font.pixelSize.smallie
            font.family: Appearance.font.family.main
            color: root.textColor
            opacity: root.dimmed ? 0.7 : 1
        }
    }

    // Name and data of a row
    Item {
        id: nameArea
        visible: !root.grid
        readonly property real start: iconArea.width + 26
        x: root.side(start, width)
        width: Math.max(0, root.width - start - 18 - root.columns.reduce((w, c) => w + c.width, 0))
        height: parent.height
        StyledText {
            id: nameText
            visible: !root.renaming
            anchors.fill: parent
            text: root.grid ? "" : root.row?.n ?? ""
            elide: Text.ElideMiddle
            textFormat: Text.PlainText
            font.pixelSize: Appearance.font.pixelSize.small
            font.family: Appearance.font.family.main
            color: root.textColor
            opacity: root.dimmed ? 0.7 : 1
        }
    }
    Row {
        visible: !root.grid
        anchors.right: parent.right
        anchors.rightMargin: 18
        height: parent.height
        Repeater {
            model: root.grid ? [] : root.columns
            StyledText {
                required property var modelData
                width: modelData.width
                height: root.height
                leftPadding: Translation.rightToLeft ? 0 : 12
                rightPadding: Translation.rightToLeft ? 12 : 0
                text: root.row === null ? "" : root.cell(modelData.key)
                horizontalAlignment: modelData.right ? Text.AlignRight : Text.AlignLeft
                elide: Text.ElideRight
                textFormat: Text.PlainText
                font.pixelSize: Appearance.font.pixelSize.smallie
                font.family: Appearance.font.family.main
                font.features: { "tnum": 1 }
                color: root.subColor
            }
        }
    }

    function cell(key) {
        const r = root.row;
        switch (key) {
        case "size":
            if (!r.d) return FilesEngine.size(r.s);
            const n = root.look?.count ?? r.count;
            return n === undefined || n === null ? "" : n === 0 ? Translation.tr("Empty") : FilesEngine.count(n);
        case "type":
            return r.b ? Translation.tr("Broken link") : FilesEngine.typeName(root.look?.m ?? r.m);
        case "date":
            return FilesEngine.date(r.t, false);
        case "place":
            return r.p ?? "";
        case "deleted":
            return r.dt ? FilesEngine.date(new Date(r.dt).getTime() / 1000, false) : "";
        }
        return "";
    }

    Loader {
        id: editor
        active: root.renaming
        x: root.grid ? 4 : root.side(nameArea.start - 8, width)
        y: root.grid ? label.y - 3 : (root.height - height) / 2
        width: root.grid ? root.width - 8 : Math.max(220, Math.min(nameArea.width, 520))
        sourceComponent: FilesField {
            id: field
            property bool closed: false
            implicitHeight: 30
            text: root.row?.n ?? ""
            horizontalAlignment: root.grid ? TextInput.AlignHCenter : TextInput.AlignLeft
            Component.onCompleted: {
                forceActiveFocus();
                // Without the extension, which is almost never what one wants to change
                const dot = root.row?.d ? -1 : text.lastIndexOf(".");
                if (dot > 0) select(0, /\.tar\.[^.]+$/i.test(text) ? text.search(/\.tar\.[^.]+$/i) : dot);
                else selectAll();
            }
            function finish(save) {
                if (closed) return;
                closed = true;
                if (save && text !== root.row?.n) root.renamed(text);
                else root.renameCancelled();
            }
            onAccepted: finish(true)
            onActiveFocusChanged: if (!activeFocus) finish(true)
            Keys.onEscapePressed: finish(false)
        }
    }
}
