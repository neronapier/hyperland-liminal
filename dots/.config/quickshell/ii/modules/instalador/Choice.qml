pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/** Drop-down list of `{key, name, detail?, search?, icon?, disabled?}`. Long ones can be searched. */
AbstractButton {
    id: root

    property var options: []
    property string value: ""
    property string symbol: ""
    property string placeholder: ""
    readonly property var current: options.find(o => o.key === value) ?? null
    readonly property bool searchable: options.length > 12
    signal chosen(string key)

    implicitHeight: 40
    implicitWidth: 240
    activeFocusOnTab: true
    focusPolicy: Qt.StrongFocus
    opacity: enabled ? 1 : 0.55
    Accessible.role: Accessible.ComboBox
    Accessible.name: current?.name ?? placeholder

    onClicked: popup.opened ? popup.close() : popup.open()
    Keys.onReturnPressed: popup.open()
    Keys.onEnterPressed: popup.open()
    Keys.onDownPressed: popup.open()
    Keys.onUpPressed: popup.open()

    PointingHandInteraction {}

    background: Rectangle {
        radius: Appearance.rounding.small
        color: root.down ? Appearance.colors.colLayer2Active : root.hovered ? Appearance.colors.colLayer2Hover : Appearance.colors.colLayer2
        border.width: root.activeFocus || popup.opened ? 2 : 1
        border.color: root.activeFocus || popup.opened ? Appearance.colors.colPrimary : Appearance.colors.colOutline
    }
    contentItem: RowLayout {
        spacing: 10
        MaterialSymbol {
            Layout.leftMargin: 12
            visible: text !== ""
            text: root.current?.icon ?? root.symbol
            iconSize: 20
            color: Appearance.colors.colOnSurfaceVariant
        }
        StyledText {
            Layout.fillWidth: true
            Layout.leftMargin: root.symbol || root.current?.icon ? 0 : 14
            text: root.current?.name ?? root.placeholder
            color: root.current ? Appearance.colors.colOnSurface : Appearance.colors.colOnSurfaceVariant
            elide: Text.ElideMiddle
        }
        MaterialSymbol {
            Layout.rightMargin: 10
            text: "keyboard_arrow_down"
            iconSize: 20
            color: Appearance.colors.colOnSurfaceVariant
        }
    }

    Popup {
        id: popup
        readonly property real below: root.Window.height - root.mapToItem(null, 0, root.height).y
        readonly property bool up: below < 260 && root.mapToItem(null, 0, 0).y > below
        y: up ? -height - 4 : root.height + 4
        width: Math.max(root.width, 220)
        height: Math.min(320, (up ? root.mapToItem(null, 0, 0).y : below) - 16, Math.max(36, list.contentHeight) + (search.visible ? search.height + 6 : 0) + 2 * padding)
        margins: 8
        padding: 8
        onAboutToShow: {
            search.text = "";
            list.currentIndex = Math.max(0, root.options.findIndex(o => o.key === root.value));
            list.positionViewAtIndex(list.currentIndex, ListView.Center);
        }
        onOpened: search.visible ? search.forceActiveFocus() : list.forceActiveFocus()
        onClosed: if (!root.Window.activeFocusItem || !root.activeFocus) root.forceActiveFocus()

        background: Item {
            StyledRectangularShadow { target: panel }
            Rectangle {
                id: panel
                anchors.fill: parent
                radius: Appearance.rounding.normal
                color: Appearance.m3colors.m3surfaceContainerHigh
                border.width: 1
                border.color: Appearance.colors.colOutlineVariant
            }
        }
        contentItem: ColumnLayout {
            spacing: 6
            Field {
                id: search
                Layout.fillWidth: true
                visible: root.searchable
                implicitHeight: 36
                placeholderText: Translation.tr("Search…")
                onTextChanged: list.currentIndex = 0
                Keys.onDownPressed: list.incrementCurrentIndex()
                Keys.onUpPressed: list.decrementCurrentIndex()
                Keys.onReturnPressed: list.take()
                Keys.onEnterPressed: list.take()
            }
            ListView {
                id: list
                Layout.fillWidth: true
                Layout.fillHeight: true
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                highlightMoveDuration: 0
                ScrollBar.vertical: StyledScrollBar { policy: list.contentHeight > list.height ? ScrollBar.AlwaysOn : ScrollBar.AlwaysOff }
                model: {
                    const words = Setup.plain(search.text).split(/\s+/).filter(w => w);
                    return words.length === 0 ? root.options : root.options.filter(o => {
                        const text = Setup.plain(`${o.name} ${o.detail ?? ""} ${o.search ?? ""}`);
                        return words.every(w => text.includes(w));
                    });
                }
                function take(index = currentIndex) {
                    const o = model[index];
                    if (!o || o.disabled)
                        return;
                    popup.close();
                    root.chosen(o.key);
                }
                Keys.onReturnPressed: take()
                Keys.onEnterPressed: take()
                Keys.onSpacePressed: take()

                StyledText {
                    anchors.centerIn: parent
                    visible: list.count === 0
                    text: Translation.tr("Nothing matches")
                    color: Appearance.colors.colOnSurfaceVariant
                }
                delegate: Rectangle {
                    id: item
                    required property var modelData
                    required property int index
                    width: ListView.view.width
                    height: 36
                    radius: Appearance.rounding.small
                    color: ListView.isCurrentItem ? Appearance.colors.colSecondaryContainer : "transparent"
                    MouseArea {
                        anchors.fill: parent
                        hoverEnabled: true
                        cursorShape: item.modelData.disabled ? Qt.ArrowCursor : Qt.PointingHandCursor
                        onPositionChanged: list.currentIndex = item.index
                        onClicked: list.take(item.index)
                    }
                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 10
                        anchors.rightMargin: 14
                        spacing: 10
                        MaterialSymbol {
                            visible: text !== ""
                            text: item.modelData.icon ?? ""
                            iconSize: 20
                            color: Appearance.colors.colOnSurfaceVariant
                        }
                        StyledText {
                            Layout.fillWidth: true
                            text: item.modelData.name
                            color: item.modelData.disabled ? Appearance.colors.colOnSurfaceVariant : item.ListView.isCurrentItem ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnSurface
                            elide: Text.ElideMiddle
                        }
                        StyledText {
                            visible: text !== ""
                            text: item.modelData.detail ?? ""
                            font.pixelSize: Appearance.font.pixelSize.smallie
                            color: Appearance.colors.colOnSurfaceVariant
                        }
                    }
                }
            }
        }
    }
}
