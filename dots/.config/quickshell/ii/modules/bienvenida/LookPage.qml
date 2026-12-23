pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.instalador

ColumnLayout {
    id: root
    readonly property bool dark: Appearance.m3colors.darkmode
    spacing: 0

    PageTitle {
        Layout.fillWidth: true
        text: Translation.tr("Appearance")
    }
    Lead { text: Translation.tr("The colors of the whole desktop come from the wallpaper.") }

    RowLayout {
        Layout.topMargin: 20
        Layout.fillHeight: true
        Layout.preferredHeight: 6
        spacing: 16
        uniformCellSizes: true
        Repeater {
            model: [
                { name: Translation.tr("Light"), dark: false },
                { name: Translation.tr("Dark"), dark: true }
            ]
            OptionCard {
                id: mode
                required property var modelData
                Layout.fillWidth: true
                Layout.fillHeight: true
                text: modelData.name
                chosen: root.dark === modelData.dark
                onClicked: if (!chosen) Look.setDark(modelData.dark)
                preview: Picture {
                    anchors.fill: parent
                    source: Look.picture(Look.families[0], mode.modelData.dark)
                }
            }
        }
    }

    StyledText {
        Layout.topMargin: 20
        text: Translation.tr("Wallpaper")
        font.pixelSize: Appearance.font.pixelSize.larger
        color: Appearance.colors.colOnSurface
    }
    RowLayout {
        Layout.topMargin: 10
        Layout.fillHeight: true
        Layout.preferredHeight: 5
        spacing: 16
        uniformCellSizes: true
        Repeater {
            model: Look.families
            OptionCard {
                id: wallpaper
                required property var modelData
                Layout.fillWidth: true
                Layout.fillHeight: true
                text: modelData.name
                chosen: Look.familyInUse?.dark === modelData.dark
                onClicked: if (!chosen) Look.setFamily(modelData)
                preview: Picture {
                    anchors.fill: parent
                    source: Look.picture(wallpaper.modelData, root.dark)
                }
            }
        }
    }
    RowLayout {
        Layout.topMargin: 14
        spacing: 14
        ActionButton {
            symbol: "image"
            buttonText: Translation.tr("Choose another image…")
            onClicked: Look.pick()
        }
        Hint {
            Layout.fillWidth: true
            visible: Look.error !== ""
            kind: "warn"
            text: Look.error
        }
    }
}
