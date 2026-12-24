import QtQuick

Text {
    id: root

    textFormat: Text.PlainText // As in StyledText
    renderType: Text.NativeRendering
    verticalAlignment: Text.AlignVCenter
    horizontalAlignment: Text.AlignLeft // As in StyledText
    color: Looks.colors.fg

    font {
        hintingPreference: Font.PreferDefaultHinting
        family: Looks.font.family.ui
        pixelSize: Looks.font.pixelSize.normal
        weight: Looks.font.weight.regular
        variableAxes: Looks.font.variableAxes.ui
    }

    linkColor: Looks.colors.link
}
