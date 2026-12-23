import QtQuick
import QtQuick.Controls
import qs.modules.common
import qs.modules.common.widgets

/** What the engine is doing, kept in `Setup.log`. It follows the end unless one goes up to read. */
Rectangle {
    id: root
    radius: Appearance.rounding.normal
    color: Appearance.colors.colLayer1
    border.width: list.activeFocus ? 2 : 0
    border.color: Appearance.colors.colPrimary

    ListView {
        id: list
        property bool follow: true
        anchors.fill: parent
        anchors.margins: 14
        clip: true
        activeFocusOnTab: true
        boundsBehavior: Flickable.StopAtBounds
        model: Setup.log
        onCountChanged: if (follow) Qt.callLater(positionViewAtEnd)
        onMovementEnded: follow = atYEnd
        onVisibleChanged: if (visible && follow) Qt.callLater(positionViewAtEnd)
        Component.onCompleted: Qt.callLater(positionViewAtEnd)
        Keys.onUpPressed: { follow = false; contentY = Math.max(originY, contentY - 60); }
        Keys.onDownPressed: { contentY = Math.min(originY + contentHeight - height, contentY + 60); follow = atYEnd; }
        ScrollBar.vertical: StyledScrollBar { policy: list.contentHeight > list.height ? ScrollBar.AlwaysOn : ScrollBar.AlwaysOff }
        delegate: StyledText {
            required property string line
            width: ListView.view.width - 12
            text: line
            textFormat: Text.PlainText
            wrapMode: Text.WrapAnywhere
            color: Appearance.colors.colOnSurfaceVariant
            shouldUseNumberFont: false
            font.family: Appearance.font.family.monospace
            font.pixelSize: 13
        }
    }
}
