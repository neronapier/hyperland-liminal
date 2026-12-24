import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

StyledText {
    Layout.fillWidth: true
    font.family: Appearance.font.family.title
    font.pixelSize: 26
    font.variableAxes: Appearance.font.variableAxes.title
    color: Appearance.colors.colOnLayer1
    elide: Text.ElideRight
    textFormat: Text.PlainText
    Accessible.role: Accessible.Heading
    Accessible.name: text
}
