import QtQuick
import QtQuick.Controls
import qs.modules.common
import qs.modules.common.widgets

/** Programs in columns. Only the visible ones exist; the arrows move among them and Enter opens. */
GridView {
    id: root
    property real side: 28
    readonly property int columns: Math.max(1, Math.floor((width - root.side * 2 + 12) / 292))
    signal opened(var program)

    leftMargin: root.side
    rightMargin: root.side - 12
    cellWidth: Math.floor((width - root.side * 2 + 12) / root.columns)
    cellHeight: 96
    clip: true
    boundsBehavior: Flickable.StopAtBounds
    keyNavigationEnabled: true
    activeFocusOnTab: root.count > 0
    currentIndex: 0
    highlightFollowsCurrentItem: true
    highlightMoveDuration: 0
    ScrollBar.vertical: StyledScrollBar {}

    Keys.onReturnPressed: if (root.currentItem) root.opened(root.currentItem.program)
    Keys.onEnterPressed: if (root.currentItem) root.opened(root.currentItem.program)
    Keys.onSpacePressed: if (root.currentItem) root.opened(root.currentItem.program)

    delegate: ProgramTile {
        id: tile
        required property var modelData
        required property int index
        program: tile.modelData
        width: root.cellWidth - 12
        height: root.cellHeight - 12
        focusPolicy: Qt.NoFocus
        current: root.activeFocus && GridView.isCurrentItem
        onClicked: {
            root.currentIndex = tile.index;
            root.opened(tile.program);
        }
    }
}
