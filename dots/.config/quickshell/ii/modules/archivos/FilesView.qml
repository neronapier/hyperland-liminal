pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions

/**
 * The files of a tab as tiles or as a list, with everything that the mouse and the arrows do. Only what is
 * on the screen exists, so a folder with twenty thousand files costs the same as a small one.
 */
FocusScope {
    id: root
    required property FilesTab tab
    readonly property bool grid: FilesEngine.settings.view === "grid"
    readonly property Flickable view: grid ? gridLoader.item : listLoader.item
    readonly property int count: tab.order.length
    readonly property int perRow: grid ? (view?.perRow ?? 1) : 1
    readonly property real rowHeight: grid ? (view?.cellHeight ?? 1) : FilesEngine.settings.listSize + 10
    // The frame of the keyboard is only seen while it is used
    property bool byKeyboard: false

    // What is said when there is nothing, if it is not simply that the folder is empty: { title, text }
    property var nothing: null

    signal activate(var rows, bool newTab)
    signal menu(var rows, real x, real y)
    signal renameTo(var row, string name)
    signal dropped(var uris, string to, string action, bool ours)
    signal typed(string text)
    signal zoom(int steps)
    signal reconnect()
    signal giveUp()

    // The server or the phone is no longer there
    readonly property bool lost: tab !== null && tab.error !== "" && tab.isFar && tab.farPlace === null

    readonly property var columns: {
        const c = [];
        const wide = root.width;
        if (tab.isTrash) {
            if (wide > 520) c.push({ key: "place", title: Translation.tr("Original location"), width: Math.min(280, wide * 0.28), right: false });
            if (wide > 700) c.push({ key: "size", title: Translation.tr("Size"), width: 110, right: true });
            c.push({ key: "deleted", title: Translation.tr("Deleted"), width: 150, right: false });
            return c;
        }
        if ((tab.isRecent || tab.searching) && wide > 520) c.push({ key: "place", title: Translation.tr("Folder"), width: Math.min(260, wide * 0.28), right: false });
        if (wide > 420) c.push({ key: "size", title: Translation.tr("Size"), width: 116, right: true });
        if (wide > 740) c.push({ key: "type", title: Translation.tr("Type"), width: Math.min(220, wide * 0.2), right: false });
        if (wide > 560) c.push({ key: "date", title: Translation.tr("Modified"), width: 150, right: false });
        return c;
    }

    ListModel { id: slots } // Only says how many there are: the data is in the tab

    function fit() {
        const n = root.tab?.order.length ?? 0, now = slots.count; // `count` may not know yet
        if (n < now) slots.remove(n, now - n);
        else if (n > now) slots.append(Array.from({ length: n - now }, () => ({ v: 0 })));
        lookTimer.start();
    }

    Component.onCompleted: fit()
    onTabChanged: {
        fit();
        if (tab) Qt.callLater(() => root.scrollTo(root.tab.scroll, false));
    }

    Connections {
        target: root.tab
        function onOrderChanged() {
            root.fit();
        }
        function onRowsRevisionChanged() {
            lookTimer.start();
        }
        function onReveal(index) {
            // The rows have just arrived: until then it is as tall as it was
            if (root.grid) (root.view as GridView)?.forceLayout();
            else (root.view as ListView)?.forceLayout();
            root.showIndex(index);
            root.shown = index;
            shownTimer.restart();
        }
        function onRestoreScroll(y) {
            if (root.view) root.scrollTo(y, false);
        }
        function onUriChanged() {
            root.scrollTo(0, false);
            root.byKeyboard = false;
        }
        function onRenamingChanged() {
            if (root.tab.renaming < 0) root.forceActiveFocus();
        }
    }

    // Thumbnails and how many things each folder has, only of what is seen

    Timer {
        id: lookTimer
        interval: 40
        onTriggered: root.lookAtVisible()
    }

    onWidthChanged: lookTimer.start()
    onHeightChanged: {
        lookTimer.start();
        if (shownTimer.running) root.showIndex(root.shown);
    }

    // A new window gets its place among the others after showing the file
    property int shown: -1
    Timer {
        id: shownTimer
        interval: 1500
    }
    onGridChanged: Qt.callLater(() => {
        lookTimer.start();
        if (root.tab.current >= 0) root.showIndex(root.tab.current);
    })

    function lookAtVisible() {
        if (!root.view || root.count === 0) return;
        const first = Math.max(0, Math.floor(root.view.contentY / root.rowHeight)) * root.perRow;
        const last = Math.min(root.count, (Math.ceil((root.view.contentY + root.view.height) / root.rowHeight) + 1) * root.perRow);
        const wanted = [];
        for (let i = first; i < last; i++) {
            const r = root.tab.row(i);
            if (!r || r.asked) continue;
            const pictures = r.k === "image" || r.k === "video" || r.k === "pdf";
            if (r.d ? r.count === undefined : (pictures && !r.thumb || r.m === "application/octet-stream")) wanted.push(r.u);
        }
        const size = FilesEngine.settings.gridSize * Screen.devicePixelRatio > 256 ? "x-large" : "large";
        FilesEngine.send({ do: "look", view: root.tab.viewId, uris: wanted, size: root.grid ? size : "normal" });
    }

    // Scrolling

    property real target: 0
    NumberAnimation {
        id: scrollAnimation
        target: root.view
        property: "contentY"
        duration: Appearance.animation.scroll.duration
        easing.type: Appearance.animation.scroll.type
        easing.bezierCurve: Appearance.animation.scroll.bezierCurve
    }

    readonly property real maxY: view ? Math.max(0, view.contentHeight - view.height) : 0

    function scrollTo(y, smooth) {
        if (!root.view) return;
        root.target = Math.max(0, Math.min(y, root.maxY));
        scrollAnimation.stop();
        if (smooth) {
            scrollAnimation.to = root.target;
            scrollAnimation.start();
        } else {
            root.view.contentY = root.target;
        }
    }

    function showIndex(index) {
        if (!root.view) return;
        const top = Math.floor(index / root.perRow) * root.rowHeight;
        if (top < root.view.contentY) root.scrollTo(top, false);
        else if (top + root.rowHeight > root.view.contentY + root.view.height) root.scrollTo(top + root.rowHeight - root.view.height + 8, false);
    }

    Connections {
        target: root.view
        function onContentYChanged() {
            root.tab.scroll = root.view.contentY;
            lookTimer.start();
        }
    }

    component Tile: FileItem {
        tab: root.tab
        columns: root.columns
        hovered: mouse.over === index && !mouse.banding && !FilesEngine.dragging
        dropTarget: dropArea.over === index
        focusVisible: root.activeFocus && root.byKeyboard
        onRenamed: name => {
            const row = tab.rows.get(tab.renaming);
            tab.renaming = -1;
            root.renameTo(row, name);
        }
        onRenameCancelled: tab.renaming = -1
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 0

        // Header of the list
        Item {
            Layout.fillWidth: true
            visible: !root.grid
            implicitHeight: 34

            component HeaderButton: RippleButton {
                id: header
                required property string key
                required property string title
                property bool toRight: false
                readonly property bool active: root.tab.by === key
                implicitHeight: 28
                horizontalPadding: 12
                buttonRadius: Appearance.rounding.verysmall
                pointingHandCursor: false
                Accessible.name: title
                onClicked: root.tab.sort(key, active ? !root.tab.desc : key === "size" || key === "date" || key === "deleted")
                contentItem: Item {
                    Row {
                        anchors.verticalCenter: parent.verticalCenter
                        x: header.toRight !== Translation.rightToLeft ? parent.width - width : 0
                        spacing: 4
                        StyledText {
                            text: header.title
                            font.pixelSize: Appearance.font.pixelSize.smallie
                            color: header.active ? Appearance.colors.colOnLayer1 : Appearance.colors.colSubtext
                        }
                        MaterialSymbol {
                            visible: header.active
                            anchors.verticalCenter: parent.verticalCenter
                            text: root.tab.desc ? "arrow_downward" : "arrow_upward"
                            iconSize: Appearance.font.pixelSize.small
                            color: Appearance.colors.colPrimary
                        }
                    }
                }
            }

            HeaderButton {
                anchors.left: parent.left
                anchors.leftMargin: 14 + FilesEngine.settings.listSize
                anchors.verticalCenter: parent.verticalCenter
                width: Math.max(90, parent.width - headerRow.width - 32 - FilesEngine.settings.listSize)
                key: "name"
                title: Translation.tr("Name")
            }
            Row {
                id: headerRow
                anchors.right: parent.right
                anchors.rightMargin: 18
                anchors.verticalCenter: parent.verticalCenter
                Repeater {
                    model: root.columns
                    HeaderButton {
                        required property var modelData
                        key: modelData.key
                        title: modelData.title
                        toRight: modelData.right
                        width: modelData.width
                        rightPadding: modelData.right && !Translation.rightToLeft ? 0 : 12
                        leftPadding: modelData.right && Translation.rightToLeft ? 0 : 12
                    }
                }
            }
            Rectangle {
                anchors.bottom: parent.bottom
                x: 14
                width: parent.width - 28
                height: 1
                color: Appearance.colors.colOutlineVariant
                opacity: 0.5
            }
        }

        Item {
            id: area
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true

            Loader {
                id: gridLoader
                anchors.fill: parent
                active: root.grid
                sourceComponent: GridView {
                    id: gridView
                    readonly property real room: width - leftMargin - rightMargin
                    readonly property int perRow: Math.max(1, Math.floor(room / (FilesEngine.settings.gridSize + 28)))
                    leftMargin: 8
                    rightMargin: 8
                    interactive: false
                    reuseItems: true
                    cacheBuffer: 200
                    model: slots
                    cellWidth: Math.floor(room / perRow)
                    cellHeight: FilesEngine.settings.gridSize + 64
                    ScrollBar.vertical: StyledScrollBar { policy: ScrollBar.AsNeeded }
                    delegate: Tile {
                        width: gridView.cellWidth
                        height: gridView.cellHeight
                        grid: true
                        iconSize: FilesEngine.settings.gridSize
                    }
                }
            }
            Loader {
                id: listLoader
                anchors.fill: parent
                active: !root.grid
                sourceComponent: ListView {
                    id: listView
                    interactive: false
                    reuseItems: true
                    cacheBuffer: 200
                    model: slots
                    ScrollBar.vertical: StyledScrollBar { policy: ScrollBar.AsNeeded }
                    delegate: Tile {
                        width: listView.width
                        height: root.rowHeight
                        grid: false
                        iconSize: FilesEngine.settings.listSize
                    }
                }
            }

            Rectangle { // Selection box
                id: band
                visible: mouse.banding
                readonly property real y0: mouse.startY - (root.view?.contentY ?? 0)
                x: Math.min(mouse.startX, mouse.mouseX)
                y: Math.min(y0, mouse.mouseY)
                width: Math.abs(mouse.mouseX - mouse.startX)
                height: Math.abs(mouse.mouseY - y0)
                radius: 4
                color: ColorUtils.applyAlpha(Appearance.colors.colPrimary, 0.16)
                border.width: 1
                border.color: Appearance.colors.colPrimary
            }

            DropArea {
                id: dropArea
                property int over: -1
                anchors.fill: parent
                keys: ["text/uri-list"]

                function folderAt(x, y) {
                    const i = mouse.indexAt(x, y);
                    const r = i >= 0 ? root.tab.row(i) : null;
                    return r?.d && !FilesEngine.dragging?.uris.includes(r.u) ? i : -1;
                }
                onEntered: drag => drag.accepted = drag.hasUrls || drag.formats.includes("text/uri-list")
                onPositionChanged: drag => {
                    over = folderAt(drag.x, drag.y);
                    edge.y = drag.y;
                }
                onExited: {
                    over = -1;
                    edge.y = -1;
                }
                onDropped: drop => {
                    const to = over >= 0 ? root.tab.row(over).u : root.tab.isFolder ? root.tab.uri : root.tab.isTrash ? "trash:///" : "";
                    over = -1;
                    edge.y = -1;
                    const ours = FilesEngine.dragging;
                    const uris = ours ? ours.uris : drop.getDataAsString("text/uri-list").split(/\r?\n/).filter(u => u.startsWith("file:"));
                    // Leaving something where it was does nothing
                    if (to === "" || uris.length === 0 || ours && ours.from === to) {
                        drop.accepted = false;
                        return;
                    }
                    // Whoever gives the files must not delete them: we already move them
                    drop.accept(Qt.CopyAction);
                    root.dropped(uris, to, root.actionOf(drop), ours !== null);
                }
            }

            // Scrolls when something is taken to the edge
            Timer {
                id: edge
                property real y: -1
                interval: 16
                repeat: true
                running: y >= 0 && (y < 36 || y > area.height - 36)
                onTriggered: {
                    const step = y < 36 ? (y - 36) / 2 : (y - area.height + 36) / 2;
                    root.scrollTo(root.view.contentY + step, false);
                    if (mouse.banding) mouse.updateBand();
                }
            }

            MouseArea {
                id: mouse
                anchors.fill: parent
                acceptedButtons: Qt.LeftButton | Qt.RightButton | Qt.MiddleButton
                hoverEnabled: true
                preventStealing: true

                property int over: -1
                property real startX
                property real startY // In the content, so that it stays when scrolling
                property int pressedIndex: -1
                property bool onItem: false
                property bool banding: false
                property bool ready: false // The button is down and nothing has been decided yet
                property bool collapse: false // On release, only this one stays selected
                property var before: []

                function indexAt(x, y) {
                    if (!root.view) return -1;
                    const cy = y + root.view.contentY;
                    if (cy < 0) return -1;
                    if (!root.grid) {
                        const i = Math.floor(cy / root.rowHeight);
                        return i < root.count ? i : -1;
                    }
                    const place = Math.floor((x - root.view.leftMargin) / root.view.cellWidth);
                    const col = Translation.rightToLeft ? root.perRow - 1 - place : place;
                    if (col < 0 || col >= root.perRow) return -1;
                    const i = Math.floor(cy / root.rowHeight) * root.perRow + col;
                    return i < root.count ? i : -1;
                }

                function hit(index, x, y) {
                    const item = index >= 0 ? root.view.itemAtIndex(index) : null;
                    if (!item) return false;
                    const p = mapToItem(item, x, y);
                    return item.hits(p.x, p.y);
                }

                function updateBand() {
                    const v = root.view;
                    const y = mouseY + v.contentY;
                    const [top, bottom] = [Math.max(0, Math.min(startY, y)), Math.max(startY, y)];
                    const [left, right] = [Math.min(startX, mouseX), Math.max(startX, mouseX)];
                    const ids = [];
                    const lastRow = Math.min(Math.floor(bottom / root.rowHeight), Math.ceil(root.count / root.perRow) - 1);
                    for (let r = Math.floor(top / root.rowHeight); r <= lastRow; r++) {
                        for (let c = 0; c < root.perRow; c++) {
                            const i = r * root.perRow + c;
                            if (i >= root.count) break;
                            if (root.grid) {
                                const x0 = v.leftMargin + (Translation.rightToLeft ? root.perRow - 1 - c : c) * v.cellWidth + 8, y0 = r * v.cellHeight + 8;
                                if (x0 > right || x0 + v.cellWidth - 16 < left || y0 > bottom || y0 + v.cellHeight - 16 < top) continue;
                            }
                            ids.push(root.tab.order[i]);
                        }
                    }
                    root.tab.select(before.concat(ids));
                }

                onPressed: event => {
                    root.forceActiveFocus();
                    root.byKeyboard = false;
                    const i = indexAt(event.x, event.y);
                    const inside = hit(i, event.x, event.y);
                    const ctrl = event.modifiers & Qt.ControlModifier, shift = event.modifiers & Qt.ShiftModifier;
                    // In the list, the whole row selects, but only the name can be dragged
                    pressedIndex = inside || !root.grid && !ctrl && !shift ? i : -1;
                    onItem = inside;
                    startX = event.x;
                    startY = event.y + root.view.contentY;
                    collapse = false;
                    if (event.button === Qt.MiddleButton) return;
                    if (event.button === Qt.RightButton) {
                        if (pressedIndex >= 0) {
                            if (!root.tab.selection.has(root.tab.order[i])) root.tab.selectOnly(i);
                            root.menu(root.tab.selectedRows(), event.x, event.y);
                        } else {
                            root.tab.clearSelection();
                            root.menu([], event.x, event.y);
                        }
                        return;
                    }
                    ready = true;
                    before = ctrl || shift ? root.tab.selection.list : [];
                    const at = inside ? i : pressedIndex;
                    if (at < 0) {
                        if (!ctrl && !shift) root.tab.clearSelection();
                    } else if (shift) {
                        root.tab.selectTo(at, ctrl);
                    } else if (ctrl) {
                        root.tab.toggle(at);
                    } else if (root.tab.selection.has(root.tab.order[at])) {
                        // It may be the start of dragging all of them
                        collapse = true;
                        root.tab.current = root.tab.anchor = at;
                    } else {
                        root.tab.selectOnly(at);
                    }
                }

                onPositionChanged: event => {
                    if (banding) {
                        edge.y = event.y;
                        updateBand();
                        return;
                    }
                    over = indexAt(event.x, event.y);
                    if (root.grid && !hit(over, event.x, event.y)) over = -1;
                    if (!ready || !(pressedButtons & Qt.LeftButton)) return;
                    const far = Math.hypot(event.x - startX, event.y + root.view.contentY - startY) > 8;
                    if (!far) return;
                    ready = false;
                    if (onItem && root.tab.selection.size > 0) {
                        root.startDrag();
                    } else {
                        if (before.length === 0) root.tab.clearSelection();
                        collapse = false;
                        banding = true;
                        updateBand();
                    }
                }

                onReleased: event => {
                    if (collapse && !banding && event.button === Qt.LeftButton) root.tab.selectOnly(root.tab.current);
                    if (event.button === Qt.MiddleButton && pressedIndex >= 0) {
                        const r = root.tab.row(pressedIndex);
                        if (r?.d) root.activate([r], true);
                    }
                    finish();
                }
                onCanceled: finish()
                onExited: over = -1
                function finish() {
                    banding = ready = collapse = false;
                    edge.y = -1;
                }

                onDoubleClicked: event => {
                    if (event.button !== Qt.LeftButton || event.modifiers & (Qt.ControlModifier | Qt.ShiftModifier)) return;
                    ready = collapse = false;
                    const r = pressedIndex >= 0 ? root.tab.row(pressedIndex) : null;
                    if (r) root.activate([r], false);
                }

                onWheel: event => {
                    if (event.modifiers & Qt.ControlModifier) {
                        root.zoom(event.angleDelta.y > 0 ? 1 : -1);
                        return;
                    }
                    const o = Config.options.interactions.scrolling;
                    const isMouse = Math.abs(event.angleDelta.y) >= o.mouseScrollDeltaThreshold;
                    // With the wheel, whole rows: names are not left cut in half
                    const step = isMouse ? Math.max(o.mouseScrollFactor, root.grid ? root.rowHeight : root.rowHeight * 3) : o.touchpadScrollFactor;
                    const from = scrollAnimation.running ? root.target : root.view.contentY;
                    root.scrollTo(from - event.angleDelta.y / o.mouseScrollDeltaThreshold * step, isMouse);
                    over = -1;
                    if (banding) updateBand();
                }
            }
        }
    }

    // Dragging, inside and to other programs

    Item {
        id: drag
        width: 1
        height: 1
        Drag.dragType: Drag.Automatic
        Drag.supportedActions: Qt.CopyAction | Qt.MoveAction | Qt.LinkAction
        Drag.proposedAction: Qt.CopyAction
        Drag.onDragFinished: {
            Drag.active = false;
            FilesEngine.dragging = null;
            mouse.finish();
        }
    }

    Rectangle {
        id: dragCard
        property var row: null
        property int number: 0
        // It has to be drawn to take its picture, but not to be seen
        x: -2000
        width: cardRow.implicitWidth + 20
        height: 40
        radius: Appearance.rounding.small
        color: Appearance.m3colors.m3surfaceContainerHighest
        border.width: 1
        border.color: Appearance.colors.colOutlineVariant
        Row {
            id: cardRow
            anchors.centerIn: parent
            spacing: 8
            FileIcon {
                anchors.verticalCenter: parent.verticalCenter
                size: 26
                kind: dragCard.row?.k ?? "file"
                uri: dragCard.row?.u ?? ""
            }
            StyledText {
                anchors.verticalCenter: parent.verticalCenter
                width: Math.min(implicitWidth, 220)
                elide: Text.ElideMiddle
                textFormat: Text.PlainText
                text: dragCard.number > 1 ? FilesEngine.count(dragCard.number) : (dragCard.row?.n ?? "")
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnLayer3
            }
        }
    }

    /** What the keys ask for: Ctrl copies, Ctrl+Shift links and nothing moves inside the same disk. */
    function actionOf(drop) {
        return drop.proposedAction === Qt.LinkAction ? "link" : drop.proposedAction === Qt.CopyAction ? "copy" : "";
    }

    function startDrag() {
        const rows = root.tab.selectedRows();
        if (rows.length === 0) return;
        const uris = rows.map(r => r.u);
        dragCard.row = root.tab.row(mouse.pressedIndex) ?? rows[0];
        dragCard.number = rows.length;
        FilesEngine.dragging = { uris: uris, from: root.tab.uri, dirs: rows.filter(r => r.d).map(r => r.u) };
        const paths = uris.map(u => decodeURIComponentSafe(u.slice(7)));
        dragCard.grabToImage(image => {
            if (!(mouse.pressedButtons & Qt.LeftButton)) {
                FilesEngine.dragging = null;
                return;
            }
            drag.Drag.imageSource = image.url;
            drag.Drag.hotSpot = Qt.point(20, 20);
            drag.Drag.mimeData = { "text/uri-list": uris.join("\r\n") + "\r\n", "text/plain": paths.join("\n") };
            drag.Drag.active = true; // It starts a little later, and it ends in onDragFinished
        });
    }

    function decodeURIComponentSafe(text) {
        try {
            return decodeURIComponent(text);
        } catch (e) {
            return text;
        }
    }

    // Keyboard

    function move(to, event) {
        if (root.count === 0) return;
        root.byKeyboard = true;
        const i = Math.max(0, Math.min(to, root.count - 1));
        if (event.modifiers & Qt.ShiftModifier) root.tab.selectTo(i, false);
        else if (event.modifiers & Qt.ControlModifier) root.tab.current = i;
        else root.tab.selectOnly(i);
        root.showIndex(i);
        root.tell();
    }

    // The files are drawn, not focused one by one: the screen reader only knows what is said here
    Accessible.role: Accessible.List
    Accessible.name: tab?.title ?? ""
    Accessible.focusable: true

    function tell() {
        const r = root.tab.row(root.tab.current);
        if (!r) return;
        const kind = r.d ? Translation.tr("Folder") : FilesEngine.typeName(r.m);
        const off = root.tab.selection.has(r.i) ? "" : Translation.tr("Not selected");
        root.Accessible.announce([r.n, kind, off].filter(t => t !== "").join(", "), Accessible.Assertive);
    }
    onActiveFocusChanged: if (activeFocus) Qt.callLater(root.tell)

    activeFocusOnTab: true
    // Whoever gets here with Tab lets go of the key here: it has to be seen where they are
    Keys.onReleased: event => {
        event.accepted = false;
        if (event.key !== Qt.Key_Tab && event.key !== Qt.Key_Backtab) return;
        root.byKeyboard = true;
        if (root.tab.current < 0 && root.count > 0) {
            root.tab.current = 0;
            root.tell();
        }
    }

    Keys.onPressed: event => {
        const now = root.tab.current;
        const page = Math.max(1, Math.floor((root.view?.height ?? 1) / root.rowHeight)) * root.perRow;
        const alt = event.modifiers & Qt.AltModifier;
        event.accepted = true;
        switch (alt ? -1 : event.key) {
        case Qt.Key_Down: root.move(now < 0 ? 0 : now + root.perRow > root.count - 1 && Math.floor(now / root.perRow) === Math.floor((root.count - 1) / root.perRow) ? now : now + root.perRow, event); return;
        case Qt.Key_Up: root.move(now < 0 ? 0 : now - root.perRow < 0 ? now : now - root.perRow, event); return;
        case Qt.Key_Left: if (root.grid) { root.move(Translation.rightToLeft ? now + 1 : now - 1, event); return; } break;
        case Qt.Key_Right: if (root.grid) { root.move(Translation.rightToLeft ? now - 1 : now + 1, event); return; } break;
        case Qt.Key_Home: root.move(0, event); return;
        case Qt.Key_End: root.move(root.count - 1, event); return;
        case Qt.Key_PageDown: if (event.modifiers & Qt.ControlModifier) break; root.move(now + page, event); return;
        case Qt.Key_PageUp: if (event.modifiers & Qt.ControlModifier) break; root.move(now - page, event); return;
        case Qt.Key_Space:
            if (event.modifiers & Qt.ControlModifier && now >= 0) {
                root.tab.toggle(now);
                root.tell();
            }
            else FilesEngine.set("preview", !FilesEngine.settings.preview);
            return;
        }
        event.accepted = false;
        // Writing filters
        if (!(event.modifiers & (Qt.ControlModifier | Qt.AltModifier | Qt.MetaModifier)) && event.text.length === 1 && event.text >= " " && event.text !== "\x7f") {
            root.typed(event.text);
            event.accepted = true;
        }
    }

    // Empty, loading and errors

    Loader {
        anchors.fill: parent
        active: root.tab !== null && (root.tab.error !== "" || !root.tab.loading && root.count === 0)
        sourceComponent: Item {
            ColumnLayout {
                anchors.centerIn: parent
                width: Math.min(parent.width - 48, 460)
                spacing: 6
                MaterialSymbol {
                    Layout.alignment: Qt.AlignHCenter
                    text: root.tab.error !== "" ? (root.lost ? "cloud_off" : "error") : root.tab.filter !== "" ? "search_off" : root.tab.isTrash ? "delete"
                        : root.tab.isRecent ? "schedule" : "folder_open"
                    iconSize: 56
                    color: root.tab.error !== "" && !root.lost ? Appearance.colors.colError : Appearance.colors.colSubtext
                }
                StyledText {
                    Layout.fillWidth: true
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                    font {
                        family: Appearance.font.family.title
                        pixelSize: Appearance.font.pixelSize.larger
                        variableAxes: Appearance.font.variableAxes.title
                    }
                    color: Appearance.colors.colOnLayer1
                    text: root.lost ? Translation.tr("Not connected") : root.tab.error !== "" ? Translation.tr("This folder can't be opened")
                        : root.tab.filter !== "" ? Translation.tr("Nothing matches “%1”").arg(root.tab.filter)
                        : root.nothing ? root.nothing.title
                        : root.tab.isTrash ? Translation.tr("The trash is empty")
                        : root.tab.isRecent ? Translation.tr("No recent files") : Translation.tr("This folder is empty")
                }
                StyledText {
                    Layout.fillWidth: true
                    visible: text !== ""
                    horizontalAlignment: Text.AlignHCenter
                    wrapMode: Text.Wrap
                    color: Appearance.colors.colSubtext
                    text: {
                        if (root.tab.error !== "") return root.tab.error.charAt(0).toUpperCase() + root.tab.error.slice(1) + ".";
                        if (root.tab.filter !== "") return root.tab.deep ? "" : Translation.tr("Try searching in the subfolders too");
                        if (root.nothing) return root.nothing.text;
                        if (root.tab.isTrash) return Translation.tr("What you delete stays here until you empty it");
                        if (root.tab.isRecent) return Translation.tr("The files you open will appear here");
                        if (root.tab.total > 0) return Translation.tr("It only has hidden files. Press Ctrl+H to see them");
                        return root.tab.canWrite ? Translation.tr("Drag files here, or right-click to create something") : "";
                    }
                }
                DialogButton {
                    Layout.alignment: Qt.AlignHCenter
                    Layout.topMargin: 6
                    visible: root.tab.error !== ""
                    buttonText: root.lost ? Translation.tr("Reconnect") : Translation.tr("Try again")
                    onClicked: root.lost ? root.reconnect() : root.tab.load()
                }
            }
        }
    }

    Loader { // Only if it takes long
        anchors.centerIn: parent
        active: slowTimer.done && (root.tab?.loading ?? false) && root.count === 0
        sourceComponent: ColumnLayout {
            spacing: 14
            MaterialLoadingIndicator {
                Layout.alignment: Qt.AlignHCenter
                loading: true
                implicitSize: 56
            }
            StyledText {
                id: waitingText
                Layout.maximumWidth: Math.min(460, root.width - 48)
                visible: verySlow.done && (root.tab?.isFar ?? false)
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                color: Appearance.colors.colSubtext
                text: Translation.tr("“%1” is taking a long time to answer").arg(root.tab?.farPlace?.name ?? "")
            }
            DialogButton {
                Layout.alignment: Qt.AlignHCenter
                visible: waitingText.visible
                buttonText: Translation.tr("Stop waiting")
                onClicked: root.giveUp()
            }
            Timer {
                id: verySlow
                property bool done: false
                interval: 3000
                running: true
                onTriggered: done = true
            }
        }
        Timer {
            id: slowTimer
            property bool done: false
            interval: 300
            running: root.tab?.loading ?? false
            onRunningChanged: if (running) done = false
            onTriggered: done = true
        }
    }
}
