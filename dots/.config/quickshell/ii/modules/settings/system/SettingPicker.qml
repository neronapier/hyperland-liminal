pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** A long list with a search box. `items` are {name, detail, value, icon, search}. */
SettingDialog {
    id: root
    property var items: []
    property var value
    property string searchHint: Translation.tr("Search")
    property string emptyText: Translation.tr("Nothing matches")

    signal picked(var value)

    showAccept: false
    dialogWidth: 480

    function plain(text: string): string {
        return text.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
    }
    readonly property var found: {
        const words = root.plain(search.text).split(/\s+/).filter(w => w.length > 0);
        const index = root.index;
        if (words.length === 0) return root.items;
        // "ruso" is Ruso, then Ruso (Georgia), then Bielorruso.
        const all = words.join(" ");
        const rank = e => root.plain(e.item.name) === all ? 0 : e.text.startsWith(all) ? 1 : e.text.includes(` ${all}`) || e.text.includes(`(${all}`) ? 2 : 3;
        // The order of the list decides between equals: sort() does not keep it by itself.
        return root.items.map((item, i) => ({ item, i, text: index[i] })).filter(e => words.every(w => e.text.includes(w)))
            .sort((a, b) => rank(a) - rank(b) || a.i - b.i).map(e => e.item);
    }
    readonly property var index: root.items.map(i => root.plain(`${i.name} ${i.detail ?? ""} ${i.search ?? ""}`))

    onOpened: {
        search.text = "";
        const at = root.items.findIndex(i => i.value === root.value);
        list.currentIndex = Math.max(0, at);
        list.positionViewAtIndex(list.currentIndex, ListView.Center);
        search.focusInput();
    }

    /** The keyboard stays in the search box, so the screen reader has to be told which one it is on. */
    function say() {
        const item = root.found[list.currentIndex];
        search.input.Accessible.announce(item ? [item.name, item.detail ?? ""].filter(t => t.length > 0).join(", ") : root.emptyText, Accessible.Assertive);
    }

    function choose(index: int) {
        const item = root.found[index];
        if (!item) return;
        root.close();
        root.picked(item.value);
    }

    SettingField {
        id: search
        placeholder: root.searchHint
        input.onTextChanged: list.currentIndex = 0
        input.onTextEdited: Qt.callLater(root.say)
        onAccepted: root.choose(list.currentIndex)
        Keys.onDownPressed: {
            list.currentIndex = Math.min(list.count - 1, list.currentIndex + 1);
            root.say();
        }
        Keys.onUpPressed: {
            list.currentIndex = Math.max(0, list.currentIndex - 1);
            root.say();
        }
    }
    ListView {
        id: list
        Layout.fillWidth: true
        Layout.preferredHeight: 320
        clip: true
        model: root.found
        boundsBehavior: Flickable.StopAtBounds
        highlightMoveDuration: 0
        ScrollBar.vertical: StyledScrollBar {}

        delegate: ItemDelegate {
            id: entry
            required property var modelData
            required property int index
            width: list.width - 10
            height: 46
            focusPolicy: Qt.NoFocus
            onClicked: root.choose(entry.index)
            HoverHandler { cursorShape: Qt.PointingHandCursor }
            background: Rectangle {
                radius: Appearance.rounding.small
                color: entry.ListView.isCurrentItem ? Appearance.colors.colSecondaryContainer : entry.hovered ? Appearance.colors.colLayer3Hover : "transparent"
            }
            contentItem: RowLayout {
                spacing: 10
                Loader {
                    active: (entry.modelData.icon ?? "").length > 0
                    visible: active
                    sourceComponent: AppIcon {
                        implicitSize: 26
                        source: entry.modelData.icon
                    }
                }
                StyledText {
                    Layout.fillWidth: true
                    text: entry.modelData.name
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    color: entry.ListView.isCurrentItem ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnSurface
                }
                StyledText {
                    Layout.maximumWidth: 190
                    text: entry.modelData.detail ?? ""
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    color: entry.ListView.isCurrentItem ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnSurfaceVariant
                }
                MaterialSymbol {
                    visible: entry.modelData.value === root.value
                    text: "check"
                    iconSize: 20
                    color: Appearance.colors.colPrimary
                }
            }
        }
        StyledText {
            anchors.centerIn: parent
            visible: list.count === 0
            text: root.emptyText
            color: Appearance.colors.colOnSurfaceVariant
        }
    }
}
