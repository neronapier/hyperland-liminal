import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

StyledFlickable {
    id: root
    property string title
    property real baseWidth: 720
    property bool forceWidth: false
    property real bottomContentPadding: 100

    default property alias contentData: contentColumn.data

    clip: true
    contentHeight: contentColumn.implicitHeight + root.bottomContentPadding // Add some padding at the bottom
    implicitWidth: contentColumn.implicitWidth

    // What has the keyboard is always in sight.
    readonly property Item focused: Window.activeFocusItem
    onFocusedChanged: {
        for (let i = root.focused; i; i = i.parent) {
            if (i !== contentColumn) continue;
            const y = root.focused.mapToItem(root.contentItem, 0, 0).y;
            const bottom = y + Math.min(root.focused.height, root.height - 48);
            if (y < root.contentY + 12) root.contentY = Math.max(0, y - 24);
            else if (bottom > root.contentY + root.height - 12) root.contentY = Math.min(root.contentHeight - root.height, bottom - root.height + 24);
            return;
        }
    }
    
    ColumnLayout {
        id: contentColumn
        width: root.forceWidth ? Math.min(root.width - 56, root.baseWidth) : Math.max(root.baseWidth, implicitWidth)
        anchors {
            top: parent.top
            horizontalCenter: parent.horizontalCenter
            margins: 24
        }
        spacing: 30

        StyledText {
            Layout.fillWidth: true
            visible: text.length > 0
            text: root.title
            font.family: Appearance.font.family.title
            font.pixelSize: 26
            font.variableAxes: Appearance.font.variableAxes.title
            color: Appearance.colors.colOnLayer1
            elide: Text.ElideRight
            Accessible.role: Accessible.Heading
            Accessible.name: text
        }
    }

}
