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
        }
    }

}
