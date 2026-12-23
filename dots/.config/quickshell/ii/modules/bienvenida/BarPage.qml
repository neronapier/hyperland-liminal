pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.instalador

ColumnLayout {
    id: root
    readonly property var bar: Config.options.bar
    readonly property string side: bar.vertical ? (bar.bottom ? "right" : "left") : (bar.bottom ? "bottom" : "top")
    readonly property string wallpaper: Look.picture(Look.familyInUse ?? Look.families[0], Appearance.m3colors.darkmode)
    spacing: 0

    PageTitle {
        Layout.fillWidth: true
        text: Translation.tr("Bar")
    }
    Lead { text: Translation.tr("It holds the open workspaces, the clock and the quick settings.") }

    RowLayout {
        Layout.topMargin: 20
        Layout.fillHeight: true
        Layout.preferredHeight: 5
        spacing: 16
        uniformCellSizes: true
        Repeater {
            model: [
                { side: "top", name: Translation.tr("Top") },
                { side: "bottom", name: Translation.tr("Bottom") },
                { side: "left", name: Translation.tr("Left") },
                { side: "right", name: Translation.tr("Right") }
            ]
            OptionCard {
                id: place
                required property var modelData
                Layout.fillWidth: true
                Layout.fillHeight: true
                text: modelData.name
                chosen: root.side === modelData.side
                onClicked: {
                    root.bar.vertical = modelData.side === "left" || modelData.side === "right";
                    root.bar.bottom = modelData.side === "bottom" || modelData.side === "right";
                }
                preview: BarPreview {
                    anchors.fill: parent
                    side: place.modelData.side
                    style: root.bar.cornerStyle
                    wallpaper: root.wallpaper
                }
            }
        }
    }

    StyledText {
        Layout.topMargin: 20
        text: Translation.tr("Shape")
        font.pixelSize: Appearance.font.pixelSize.larger
        color: Appearance.colors.colOnSurface
    }
    RowLayout {
        Layout.topMargin: 10
        Layout.fillHeight: true
        Layout.preferredHeight: 6
        spacing: 16
        uniformCellSizes: true
        Repeater {
            model: [
                { style: 0, name: Translation.tr("Rounded screen") },
                { style: 1, name: Translation.tr("Floating") },
                { style: 2, name: Translation.tr("Straight") }
            ]
            OptionCard {
                id: shape
                required property var modelData
                Layout.fillWidth: true
                Layout.fillHeight: true
                text: modelData.name
                chosen: root.bar.cornerStyle === modelData.style
                onClicked: root.bar.cornerStyle = modelData.style
                preview: BarPreview {
                    anchors.fill: parent
                    side: root.side
                    style: shape.modelData.style
                    wallpaper: root.wallpaper
                }
            }
        }
    }
}
