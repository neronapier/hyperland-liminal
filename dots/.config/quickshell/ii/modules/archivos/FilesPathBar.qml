pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions

/**
 * Where one is: each folder is a button, and the whole address can be written.
 */
Rectangle {
    id: root
    required property FilesTab tab
    property bool editing: false
    signal go(string uri, bool newTab)
    signal dropped(var uris, string to, bool ours)
    signal finished()

    implicitHeight: 38
    radius: Appearance.rounding.full
    color: editing ? Appearance.m3colors.m3surfaceContainerHighest : Appearance.colors.colLayer1
    border.width: editing ? 2 : 0
    border.color: failed !== "" ? Appearance.colors.colError : Appearance.colors.colPrimary
    property string failed: ""

    /** Short: the home folder and the disks hide what is above them. */
    readonly property var crumbs: {
        if (!tab.isFolder) return [{ n: tab.title, u: tab.uri, icon: tab.isTrash ? "delete" : "schedule" }];
        const all = tab.head.crumbs ?? [];
        const starts = [{ uri: FilesEngine.home, name: Translation.tr("Home"), icon: "home" },
            ...FilesEngine.drives.filter(d => d.uri && !d.system).map(d => ({ uri: d.uri, name: d.name || Translation.tr("Disk"), icon: d.icon }))];
        const far = tab.farPlace;
        if (far) starts.unshift({ uri: far.uri, name: far.name, icon: FilesEngine.farIcon(far) });
        for (const s of starts) {
            const i = all.findIndex(c => c.u === s.uri);
            if (i >= 0) return [{ n: s.name, u: s.uri, icon: s.icon }, ...all.slice(i + 1)];
        }
        // Of a server that is no longer connected, its folder is the only thing that says something
        if (tab.isFar) return [{ n: tab.head.path ?? "", u: tab.uri, icon: "cloud_off" }];
        return all.map((c, i) => i === 0 ? { n: Translation.tr("System"), u: c.u, icon: "computer" } : c);
    }

    /** With the address it has, or with the beginning of another one. */
    function edit(text) {
        root.failed = "";
        field.text = text ?? (tab.isFolder ? root.plain(tab.uri) : "");
        root.editing = true;
        field.forceActiveFocus();
        if (text === undefined) field.selectAll();
    }

    function plain(uri) {
        try {
            return decodeURIComponent(uri.slice(7));
        } catch (e) {
            return uri; // Not text: as an address it still works
        }
    }

    function close() {
        if (!root.editing) return;
        root.editing = false;
        suggestions.items = [];
        root.finished();
    }

    MouseArea {
        anchors.fill: parent
        enabled: !root.editing
        cursorShape: Qt.IBeamCursor
        onClicked: root.edit()
    }

    ListView {
        id: list
        visible: !root.editing
        anchors.fill: parent
        anchors.leftMargin: 4
        // The rest is free to click and write
        anchors.rightMargin: Math.min(40, Math.max(4, root.width - 4 - contentWidth))
        orientation: ListView.Horizontal
        interactive: contentWidth > width
        boundsBehavior: Flickable.StopAtBounds
        clip: true
        model: root.crumbs
        onCountChanged: Qt.callLater(positionViewAtEnd)
        onWidthChanged: Qt.callLater(positionViewAtEnd)
        delegate: Row {
            id: crumb
            required property var modelData
            required property int index
            readonly property bool last: index === root.crumbs.length - 1
            height: ListView.view.height
            MaterialSymbol {
                visible: crumb.index > 0
                anchors.verticalCenter: parent.verticalCenter
                text: Translation.rightToLeft ? "chevron_left" : "chevron_right"
                iconSize: 18
                color: Appearance.colors.colSubtext
            }
            RippleButton {
                id: button
                anchors.verticalCenter: parent.verticalCenter
                implicitHeight: 30
                horizontalPadding: 10
                buttonRadius: Appearance.rounding.full
                pointingHandCursor: false
                focusPolicy: Qt.TabFocus
                colBackground: crumbDrop.containsDrag ? Appearance.colors.colPrimaryContainer : ColorUtils.transparentize(Appearance.colors.colLayer1Hover, 1)
                Accessible.name: crumb.modelData.n
                onClicked: crumb.last ? root.edit() : root.go(crumb.modelData.u, false)
                middleClickAction: () => root.go(crumb.modelData.u, true)
                focusGap: 0
                contentItem: Row {
                    spacing: 6
                    MaterialSymbol {
                        visible: text !== ""
                        anchors.verticalCenter: parent.verticalCenter
                        text: crumb.modelData.icon ?? ""
                        iconSize: 18
                        fill: 1
                        color: crumb.last ? Appearance.colors.colPrimary : Appearance.colors.colOnLayer1
                    }
                    StyledText {
                        anchors.verticalCenter: parent.verticalCenter
                        width: Math.min(implicitWidth, crumb.last ? Math.max(24, Math.min(360, root.width - (crumb.index > 0 ? 50 : 56))) : 180)
                        text: crumb.modelData.n
                        elide: Text.ElideMiddle
                        textFormat: Text.PlainText
                        font.family: Appearance.font.family.main
                        font.pixelSize: Appearance.font.pixelSize.small
                        font.weight: crumb.last ? Font.DemiBold : Font.Normal
                        color: Appearance.colors.colOnLayer1
                    }
                }
                Rectangle {
                    anchors.fill: parent
                    visible: crumbDrop.containsDrag
                    radius: height / 2
                    color: "transparent"
                    border.width: 2
                    border.color: Appearance.colors.colPrimary
                }
                DropArea {
                    id: crumbDrop
                    anchors.fill: parent
                    enabled: root.tab.isFolder && !crumb.last
                    keys: ["text/uri-list"]
                    onDropped: drop => {
                        const ours = FilesEngine.dragging;
                        const uris = ours ? ours.uris : drop.getDataAsString("text/uri-list").split(/\r?\n/).filter(u => u.startsWith("file:"));
                        drop.accept(Qt.CopyAction);
                        if (uris.length > 0) root.dropped(uris, crumb.modelData.u, ours !== null && drop.proposedAction !== Qt.CopyAction);
                    }
                }
            }
        }
    }

    TextInput {
        id: field
        visible: root.editing
        anchors.fill: parent
        anchors.leftMargin: 16
        anchors.rightMargin: 16
        verticalAlignment: TextInput.AlignVCenter
        clip: true
        selectByMouse: true
        color: Appearance.colors.colOnLayer2
        selectedTextColor: Appearance.colors.colOnPrimary
        selectionColor: Appearance.colors.colPrimary
        renderType: Text.NativeRendering
        font.family: Appearance.font.family.main
        font.pixelSize: Appearance.font.pixelSize.small
        onTextEdited: {
            root.failed = "";
            FilesEngine.ask({ do: "complete", text: text, base: root.tab.uri }, r => {
                suggestions.items = root.editing ? r.items : [];
                suggestions.index = -1;
            });
        }
        onAccepted: {
            const text = suggestions.index >= 0 ? suggestions.items[suggestions.index] : field.text;
            FilesEngine.ask({ do: "resolve", text: text, base: root.tab.uri }, r => {
                if (r.error) {
                    root.failed = r.error;
                    return;
                }
                root.close();
                if (r.dir) root.tab.go(r.uri, null);
                else root.tab.go(r.parent, [r.uri]);
            });
        }
        onActiveFocusChanged: if (!activeFocus) root.close()
        Keys.onEscapePressed: root.close()
        Keys.onPressed: event => {
            const n = suggestions.items.length;
            if (event.key === Qt.Key_Down && n > 0) suggestions.index = (suggestions.index + 1) % n;
            else if (event.key === Qt.Key_Up && n > 0) suggestions.index = (suggestions.index + n - 1) % n;
            else if (event.key === Qt.Key_Tab && n > 0) suggestions.take(Math.max(0, suggestions.index));
            else return;
            event.accepted = true;
        }
    }

    Popup {
        id: suggestions
        property var items: []
        property int index: -1
        function take(i) {
            field.text = items[i];
            field.textEdited();
        }
        visible: root.editing && (items.length > 0 || root.failed !== "")
        focus: false
        closePolicy: Popup.NoAutoClose
        y: root.height + 6
        width: Math.min(root.width, 520)
        padding: 6
        background: Rectangle {
            radius: Appearance.rounding.normal
            color: Appearance.m3colors.m3surfaceContainerHigh
            border.width: 1
            border.color: Appearance.colors.colOutlineVariant
        }
        contentItem: Column {
            StyledText {
                visible: root.failed !== ""
                width: parent.width
                padding: 8
                wrapMode: Text.Wrap
                textFormat: Text.PlainText
                text: root.failed.charAt(0).toUpperCase() + root.failed.slice(1)
                color: Appearance.colors.colError
            }
            Repeater {
                model: root.failed === "" ? suggestions.items : []
                RippleButton {
                    id: suggestion
                    Accessible.name: modelData
                    required property string modelData
                    required property int index
                    width: parent.width
                    implicitHeight: 34
                    buttonRadius: Appearance.rounding.verysmall
                    focusPolicy: Qt.NoFocus
                    pointingHandCursor: false
                    colBackground: suggestions.index === index ? Appearance.colors.colLayer3Hover : "transparent"
                    downAction: () => suggestions.take(index)
                    contentItem: RowLayout {
                        spacing: 8
                        FileIcon {
                            Layout.leftMargin: 4
                            size: 20
                            kind: "folder"
                        }
                        StyledText {
                            Layout.fillWidth: true
                            text: suggestion.modelData
                            textFormat: Text.PlainText
                            elide: Text.ElideMiddle
                            color: Appearance.colors.colOnLayer3
                        }
                    }
                }
            }
        }
    }
}
