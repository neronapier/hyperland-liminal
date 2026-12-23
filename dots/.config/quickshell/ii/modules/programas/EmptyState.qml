import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

/** What is said when there is nothing to show, with what can be done about it. */
ColumnLayout {
    id: root
    property string icon
    property string title
    property string text
    default property alias actions: row.data

    width: Math.min(420, (parent?.width ?? 420) - 56)
    spacing: 8

    MaterialShapeWrappedMaterialSymbol {
        Layout.alignment: Qt.AlignHCenter
        Layout.bottomMargin: 8
        text: root.icon
        iconSize: 40
        padding: 18
    }
    StyledText {
        Layout.fillWidth: true
        horizontalAlignment: Text.AlignHCenter
        text: root.title
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        font.family: Appearance.font.family.title
        font.pixelSize: Appearance.font.pixelSize.title
        font.variableAxes: Appearance.font.variableAxes.title
        color: Appearance.colors.colOnSurface
    }
    StyledText {
        Layout.fillWidth: true
        visible: root.text.length > 0
        horizontalAlignment: Text.AlignHCenter
        text: root.text
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        color: Appearance.colors.colOnSurfaceVariant
    }
    RowLayout {
        id: row
        Layout.alignment: Qt.AlignHCenter
        Layout.topMargin: 8
        spacing: 8
    }
}
