pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

ColumnLayout {
    id: root

    readonly property bool canNext: Setup.manual.length > 0 && !Setup.planning && Setup.planned !== null
    readonly property string hint: !visible || Setup.planning ? "" : root.missing !== "" ? root.missing : Setup.planError || (Setup.planned?.warnings ?? [])[Setup.info?.secureBoot === "on" ? 1 : 0] || ""
    readonly property string hintKind: root.missing !== "" ? "info" : "warn"
    readonly property string missing: {
        const mounts = Setup.manual.map(o => o.mount ?? "");
        if (!mounts.includes("/"))
            return Translation.tr("Choose or create a partition for «/», where the system goes.");
        if (!mounts.some(Setup.isBoot))
            return Translation.tr("Choose or create a FAT32 partition for «/boot», of 1 GiB if it is new.");
        return "";
    }

    // It needs a table before anything else, and there is nothing in it to lose
    readonly property bool blank: !Setup.disk?.table && (Setup.disk?.parts.every(p => p.fs === "free") ?? false)

    /** The disk with the changes made here. It is only a drawing: the engine checks and decides. */
    readonly property var parts: {
        const disk = Setup.disk;
        if (!disk)
            return [];
        const empty = [{ path: "", start: Setup.mib, size: disk.size - 2 * Setup.mib, fs: "free", label: "", os: "", min_size: 0, mount: "" }];
        let list = root.blank ? empty : disk.parts.map(p => Object.assign({}, p, { mount: "" }));
        let made = 0;
        for (const o of Setup.manual) {
            if (o.op === "table") {
                list = empty;
            } else if (o.op === "delete") {
                list = root.join(list.map(p => p.path === o.part ? Object.assign({}, p, { path: "", fs: "free", label: "", os: "", min_size: 0 }) : p));
            } else if (o.op === "use") {
                list = list.map(p => p.path === o.part ? Object.assign({}, p, o.format ? { fs: o.fs, label: o.label, os: "", new: true } : {}, { mount: o.mount, change: o }) : p);
            } else if (o.op === "create") {
                const i = list.findIndex(p => p.fs === "free" && p.start <= o.start && o.start + o.size <= p.start + p.size);
                if (i < 0)
                    continue;
                const hole = list[i];
                made++;
                const before = o.start - hole.start;
                const rest = hole.size - before - o.size;
                list.splice(i, 1,
                    ...(before >= Setup.mib ? [Object.assign({}, hole, { size: before })] : []),
                    { path: Translation.tr("New %1").arg(made), start: o.start, size: o.size, fs: o.fs, label: o.label, os: "", min_size: 0, mount: o.mount, new: true, order: made, change: o, encrypted: o.encrypt },
                    ...(rest >= Setup.mib ? [Object.assign({}, hole, { start: o.start + o.size, size: rest })] : []));
            }
        }
        return list;
    }
    function join(list) {
        const out = [];
        for (const p of list) {
            const last = out[out.length - 1];
            if (p.fs === "free" && last?.fs === "free")
                out[out.length - 1] = Object.assign({}, last, { size: p.start + p.size - last.start });
            else
                out.push(p);
        }
        return out;
    }

    property real selectedStart: -1
    readonly property var selected: root.parts.find(p => p.start === root.selectedStart) ?? null

    /** Only what has been accepted counts, not what was tried in the dialog. */
    function countEncrypted() {
        Setup.encrypt = Setup.manual.some(o => o.encrypt);
    }
    function change(ops) {
        Setup.manual = root.blank && ops.length && ops[0].op !== "table" ? [{ op: "table" }, ...ops] : ops;
        root.countEncrypted();
        Setup.planned = null;
        Setup.planError = "";
        Setup.replan();
    }
    function remove(p) {
        const ops = Setup.manual.filter(o => o !== p.change);
        root.change(p.change?.op === "create" ? ops : [...ops, { op: "delete", part: p.path }]);
        const hole = root.parts.find(q => q.start <= p.start && p.start < q.start + q.size);
        root.selectedStart = hole?.start ?? -1;
    }
    function focusFirst() {
        if (root.selectedStart < 0 && root.parts.length)
            root.selectedStart = root.parts[0].start;
        table.forceActiveFocus(Qt.TabFocusReason);
    }

    spacing: 12

    RowLayout {
        spacing: 12
        MaterialSymbol {
            text: Setup.disk?.removable ? "usb" : "hard_drive"
            iconSize: 22
            color: Appearance.colors.colOnSurfaceVariant
        }
        StyledText {
            Layout.fillWidth: true
            text: Setup.disk ? Setup.diskName(Setup.disk) : ""
            color: Appearance.colors.colOnSurface
            elide: Text.ElideRight
        }
        ActionButton {
            symbol: "undo"
            enabled: Setup.manual.length > 0
            buttonText: Translation.tr("Undo all changes")
            onClicked: {
                root.change([]);
                root.selectedStart = -1;
                root.focusFirst();
            }
        }
    }

    DiskBar {
        Layout.fillWidth: true
        parts: root.parts
        pickable: () => true
        picked: p => p.start === root.selectedStart
        onChose: p => root.selectedStart = p.start
    }

    Rectangle { // Table
        id: frame
        Layout.fillWidth: true
        Layout.fillHeight: true
        radius: Appearance.rounding.small
        color: Appearance.colors.colLayer1
        border.width: table.activeFocus ? 2 : 1
        border.color: table.activeFocus ? Appearance.colors.colPrimary : Appearance.colors.colOutlineVariant

        readonly property var columns: [0.26, 0.17, 0.27, 0.16, 0.14]

        component Cells: Row {
            id: cells
            property var texts: []
            property color color: Appearance.colors.colOnSurface
            property int size: Appearance.font.pixelSize.small
            property real first: 12
            Repeater {
                model: cells.texts
                StyledText {
                    required property string modelData
                    required property int index
                    width: cells.width * [0.26, 0.17, 0.27, 0.16, 0.14][index]
                    height: cells.height
                    leftPadding: index === 0 ? cells.first : 12
                    rightPadding: 12
                    horizontalAlignment: index === 4 ? Text.AlignRight : Text.AlignLeft
                    text: modelData
                    textFormat: Text.PlainText
                    color: cells.color
                    font.pixelSize: cells.size
                    elide: Text.ElideRight
                }
            }
        }

        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 5
            spacing: 2
            Cells {
                Layout.fillWidth: true
                Layout.rightMargin: 10
                height: 30
                size: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
                texts: [Translation.tr("Name"), Translation.tr("File system"), Translation.tr("Label"), Translation.tr("Mount point"), Translation.tr("Size")]
            }
            Rectangle {
                Layout.fillWidth: true
                implicitHeight: 1
                color: Appearance.colors.colOutlineVariant
            }
            ListView {
                id: table
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                activeFocusOnTab: true
                keyNavigationEnabled: false
                boundsBehavior: Flickable.StopAtBounds
                model: root.parts.length
                currentIndex: root.parts.findIndex(p => p.start === root.selectedStart)
                highlightMoveDuration: 0
                Accessible.role: Accessible.Table
                Accessible.name: Translation.tr("Partitions")
                ScrollBar.vertical: StyledScrollBar { policy: table.contentHeight > table.height ? ScrollBar.AlwaysOn : ScrollBar.AlwaysOff }
                function go(i) {
                    const to = Math.max(0, Math.min(count - 1, i));
                    root.selectedStart = root.parts[to].start;
                    positionViewAtIndex(to, ListView.Contain);
                }
                Keys.onDownPressed: go(currentIndex + 1)
                Keys.onUpPressed: go(currentIndex - 1)
                Keys.onDeletePressed: if (deleteButton.enabled) deleteButton.clicked()
                Keys.onSpacePressed: if (root.selected) partDialog.ask(root.selected)

                delegate: Rectangle {
                    id: line
                    required property int index
                    readonly property var part: root.parts[index] ?? ({ path: "", fs: "", label: "", size: 0, mount: "" })
                    readonly property bool on: part.start === root.selectedStart
                    width: ListView.view.width
                    height: 34
                    radius: Appearance.rounding.verysmall
                    color: on ? Appearance.colors.colSecondaryContainer : area.containsMouse ? Appearance.colors.colLayer1Hover : "transparent"
                    Rectangle {
                        x: 12
                        anchors.verticalCenter: parent.verticalCenter
                        width: 14
                        height: 14
                        radius: 4
                        color: Setup.partColor(line.part)
                        border.width: line.part.fs === "free" ? 1 : 0
                        border.color: Appearance.colors.colOutline
                    }
                    Cells {
                        width: parent.width - 10
                        height: parent.height
                        first: 38
                        color: line.on ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnSurface
                        texts: [
                            line.part.fs === "free" ? Translation.tr("Free space") : line.part.path,
                            Setup.fsName(line.part.fs) + (line.part.encrypted ? ` · ${Translation.tr("Encrypted")}` : ""),
                            line.part.label || line.part.os,
                            line.part.mount,
                            Setup.size(line.part.size)
                        ]
                    }
                    MouseArea {
                        id: area
                        anchors.fill: parent
                        hoverEnabled: true
                        onClicked: {
                            table.forceActiveFocus(Qt.MouseFocusReason);
                            root.selectedStart = line.part.start;
                        }
                        onDoubleClicked: partDialog.ask(line.part)
                    }
                }
            }
        }
    }

    RowLayout {
        spacing: 8
        ActionButton {
            symbol: "table"
            buttonText: Translation.tr("New partition table")
            onClicked: tableDialog.open()
        }
        Item { Layout.fillWidth: true }
        ActionButton {
            symbol: "add"
            enabled: root.selected?.fs === "free" && root.selected.size >= 8 * Setup.mib
            buttonText: Translation.tr("Create")
            onClicked: partDialog.ask(root.selected)
        }
        ActionButton {
            symbol: "edit"
            enabled: root.selected !== null && root.selected.fs !== "free"
            buttonText: Translation.tr("Edit")
            onClicked: partDialog.ask(root.selected)
        }
        ActionButton {
            id: deleteButton
            symbol: "delete"
            enabled: root.selected !== null && root.selected.fs !== "free"
            buttonText: Translation.tr("Delete")
            onClicked: {
                root.remove(root.selected);
                table.forceActiveFocus(Qt.TabFocusReason);
            }
        }
    }

    SetupDialog {
        id: tableDialog
        title: Translation.tr("New partition table")
        icon: "warning"
        danger: true
        acceptText: Translation.tr("Create table")
        onAccepted: {
            root.change([{ op: "table" }]);
            root.selectedStart = Setup.mib;
            table.forceActiveFocus(Qt.TabFocusReason);
        }
        StyledText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
            text: Translation.tr("An empty GPT table will be created on %1. The disk is not touched until you press Install.").arg(Setup.disk ? Setup.diskName(Setup.disk) : "")
        }
        Hint {
            Layout.fillWidth: true
            kind: "danger"
            text: Translation.tr("Everything on that disk will be erased.")
        }
    }

    PartDialog {
        id: partDialog
        parts: root.parts
        onSaved: (old, op) => {
            const ops = Setup.manual.slice();
            const i = ops.indexOf(old);
            if (i >= 0)
                op ? ops.splice(i, 1, op) : ops.splice(i, 1);
            else if (op)
                ops.push(op);
            root.change(ops);
            if (op?.op === "create")
                root.selectedStart = op.start;
        }
        onClosed: {
            root.countEncrypted();
            table.forceActiveFocus(Qt.TabFocusReason);
        }
    }
}
