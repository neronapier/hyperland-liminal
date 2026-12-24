pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings
import qs.modules.settings.system
import qs.services

/** Search and pages. `compact` leaves only the icons. */
Item {
    id: root
    property bool compact: false
    property string current
    readonly property var found: SettingsIndex.search(search.text)
    readonly property bool searching: !root.compact && search.text.trim().length > 0

    signal opened(string page, string section)
    signal expandRequested()

    function focusSearch() {
        if (root.compact) root.expandRequested();
        Qt.callLater(search.focusInput);
    }
    function clear() {
        search.text = "";
    }

    component Entry: Button {
        id: entry
        property string symbol
        property real symbolRotation: 0
        property string label
        property string detail
        property bool active: false
        property bool marked: false
        onActiveChanged: if (active) {
            list.activeEntry = entry;
            Qt.callLater(list.showCurrent);
        }
        Component.onCompleted: activeChanged()
        Layout.fillWidth: true
        implicitHeight: entry.detail.length > 0 ? 48 : 40
        activeFocusOnTab: true
        Accessible.name: entry.label
        Keys.onReturnPressed: entry.click()
        Keys.onEnterPressed: entry.click()
        HoverHandler { cursorShape: Qt.PointingHandCursor }
        background: Rectangle {
            radius: Appearance.rounding.small
            color: entry.active ? Appearance.colors.colSecondaryContainer
                : entry.down ? Appearance.colors.colLayer1Active
                : entry.hovered || entry.marked ? Appearance.colors.colLayer1Hover : "transparent"
            FocusRing { target: entry; anchors.margins: 0; radius: parent.radius }
        }
        contentItem: Item {
            MaterialSymbol {
                id: symbolItem
                anchors { left: parent.left; leftMargin: root.compact ? (parent.width - width) / 2 : 6; verticalCenter: parent.verticalCenter }
                text: entry.symbol
                rotation: entry.symbolRotation
                iconSize: 22
                fill: entry.active ? 1 : 0
                color: entry.active ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnSurfaceVariant
            }
            Column {
                visible: !root.compact
                anchors { left: parent.left; leftMargin: 40; right: parent.right; rightMargin: 4; verticalCenter: parent.verticalCenter }
                StyledText {
                    width: parent.width
                    text: entry.label
                    elide: Text.ElideRight
                    font.weight: entry.active ? Font.DemiBold : Font.Normal
                    color: entry.active ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnLayer0
                }
                StyledText {
                    width: parent.width
                    visible: entry.detail.length > 0
                    text: entry.detail
                    elide: Text.ElideRight
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    color: Appearance.colors.colOnSurfaceVariant
                }
            }
        }
        StyledToolTip {
            extraVisibleCondition: root.compact
            text: entry.label
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 10

        SettingField {
            id: search
            visible: !root.compact
            Layout.rightMargin: 6
            placeholder: Translation.tr("Search settings")
            input.leftPadding: Translation.rightToLeft ? 14 : 40
            input.rightPadding: Translation.rightToLeft ? 40 : 14
            input.Accessible.name: Translation.tr("Search settings")
            property int at: 0
            input.onTextChanged: at = 0
            onAccepted: {
                const hit = root.found[search.at];
                if (hit) root.opened(hit.page, hit.section);
            }
            Keys.onDownPressed: at = Math.min(root.found.length - 1, at + 1)
            Keys.onUpPressed: at = Math.max(0, at - 1)
            Keys.onEscapePressed: search.text = ""
            MaterialSymbol {
                parent: search.input
                anchors { left: parent.left; leftMargin: 12; verticalCenter: parent.verticalCenter }
                text: "search"
                iconSize: 20
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        SettingButton {
            visible: root.compact
            Layout.alignment: Qt.AlignHCenter
            symbol: "search"
            tip: Translation.tr("Search settings")
            onClicked: root.focusSearch()
        }

        StyledFlickable {
            id: list
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            contentHeight: column.implicitHeight + 12
            ScrollEdgeFade {
                parent: list
                target: list
                fadeSize: list.edge - 2
                color: Appearance.m3colors.m3background
            }
            readonly property Item focused: Window.activeFocusItem
            onFocusedChanged: if (focused instanceof Button) show(focused)
            // The page can also be opened from outside, or when the window is short.
            onHeightChanged: Qt.callLater(showCurrent)
            function showCurrent() {
                if (activeEntry) show(activeEntry);
            }
            property Item activeEntry: null
            readonly property real edge: 26 // What the fade covers
            function show(item: Item) {
                const y = item.mapToItem(contentItem, 0, 0).y;
                if (y < 0 || y > contentHeight) return;
                if (y + item.height + edge <= height) contentY = 0;
                else if (y < contentY + edge) contentY = Math.max(0, y - edge);
                else if (y + item.height + edge > contentY + height) contentY = Math.max(0, Math.min(contentHeight - height, y + item.height - height + edge));
            }

            ColumnLayout {
                id: column
                width: list.width - (root.compact ? 0 : 6)
                spacing: 2

                Repeater {
                    model: root.searching ? root.found : []
                    Entry {
                        required property var modelData
                        required property int index
                        symbol: modelData.icon
                        label: modelData.name
                        detail: modelData.detail
                        marked: index === search.at
                        onMarkedChanged: if (marked) Qt.callLater(list.show, this)
                        onClicked: root.opened(modelData.page, modelData.section)
                    }
                }
                StyledText {
                    visible: root.searching && root.found.length === 0
                    Layout.fillWidth: true
                    Layout.margins: 12
                    text: Translation.tr("No setting matches. Try another word.")
                    wrapMode: Text.Wrap
                    color: Appearance.colors.colOnSurfaceVariant
                }

                Repeater {
                    model: root.searching ? [] : SettingsIndex.groups
                    ColumnLayout {
                        id: group
                        required property var modelData
                        required property int index
                        Layout.fillWidth: true
                        spacing: 2
                        StyledText {
                            visible: !root.compact
                            Layout.topMargin: group.index > 0 ? 14 : 2
                            Layout.bottomMargin: 4
                            Layout.leftMargin: 14
                            text: group.modelData.name
                            font.pixelSize: Appearance.font.pixelSize.smallie
                            font.weight: Font.DemiBold
                            color: Appearance.colors.colOnSurfaceVariant
                        }
                        Rectangle {
                            visible: root.compact && group.index > 0
                            Layout.fillWidth: true
                            Layout.margins: 8
                            implicitHeight: 1
                            color: Appearance.colors.colOutlineVariant
                        }
                        Repeater {
                            model: group.modelData.pages
                            Entry {
                                required property var modelData
                                symbol: modelData.icon
                                symbolRotation: modelData.iconRotation ?? 0
                                label: modelData.name
                                active: root.current === modelData.id
                                onClicked: root.opened(modelData.id, "")
                            }
                        }
                    }
                }
            }
        }
    }
}
