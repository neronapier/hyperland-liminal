pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.instalador

ColumnLayout {
    id: root
    readonly property string sup: Config.options.cheatsheet.superKey
    spacing: 0

    PageTitle {
        Layout.fillWidth: true
        text: Translation.tr("Essential shortcuts")
    }
    Lead { text: Translation.tr("The Super key is the one with the Windows logo. On its own, it opens the search: programs, files and calculations.") }

    GridLayout {
        Layout.fillWidth: true
        Layout.topMargin: 22
        columns: 2
        uniformCellWidths: true
        columnSpacing: 36
        rowSpacing: 0
        Repeater {
            model: [
                { keys: [root.sup], name: Translation.tr("Search") },
                { keys: [root.sup, Translation.tr("Enter")], name: Translation.tr("Terminal") },
                { keys: [root.sup, "E"], name: Translation.tr("Files") },
                { keys: [root.sup, "W"], name: Translation.tr("Browser") },
                { keys: [root.sup, "Q"], name: Translation.tr("Close the window") },
                { keys: [root.sup, "1 … 0"], name: Translation.tr("Change workspace") },
                { keys: [root.sup, "N"], name: Translation.tr("Quick settings and notifications") },
                { keys: [root.sup, "I"], name: Translation.tr("Settings") },
                { keys: [root.sup, "L"], name: Translation.tr("Lock the screen") },
                { keys: [root.sup, "Shift", "F1"], name: Translation.tr("Open this window again") }
            ]
            RowLayout {
                id: line
                required property var modelData
                Layout.fillWidth: true
                Layout.preferredHeight: 42
                spacing: 12
                Row {
                    Layout.preferredWidth: 138
                    spacing: 4
                    Repeater {
                        model: line.modelData.keys
                        KeyboardKey {
                            required property string modelData
                            key: modelData
                            pixelSize: Appearance.font.pixelSize.small
                        }
                    }
                }
                StyledText {
                    Layout.fillWidth: true
                    text: line.modelData.name
                    wrapMode: Text.Wrap
                    maximumLineCount: 2
                    elide: Text.ElideRight
                    color: Appearance.colors.colOnSurface
                }
            }
        }
    }

    ActionButton {
        Layout.topMargin: 14
        symbol: "keyboard"
        buttonText: Translation.tr("See all the shortcuts (Super + F1)")
        onClicked: Quickshell.execDetached(["qs", "-p", Quickshell.shellPath(""), "ipc", "call", "cheatsheet", "open"])
    }

    Item { Layout.fillHeight: true }
    StyledText {
        text: Translation.tr("To go further")
        font.pixelSize: Appearance.font.pixelSize.larger
        color: Appearance.colors.colOnSurface
    }
    Flow {
        Layout.fillWidth: true
        Layout.topMargin: 10
        spacing: 8
        ActionButton {
            symbol: "settings"
            buttonText: Translation.tr("Settings")
            onClicked: Quickshell.execDetached(["qs", "-p", Quickshell.shellPath("settings.qml")])
        }
        ActionButton {
            symbol: "fact_check"
            buttonText: Translation.tr("Check this computer")
            onClicked: Quickshell.execDetached(["liminal", "settings", "check"])
        }
        ActionButton {
            symbol: "menu_book"
            buttonText: Translation.tr("Guide")
            onClicked: Qt.openUrlExternally("https://liminal.mi-aula.com/guia.html")
        }
        ActionButton {
            symbol: "bug_report"
            buttonText: Translation.tr("Report a problem")
            onClicked: Qt.openUrlExternally("https://github.com/neronapier/hyperland-liminal/issues")
        }
    }
    StyledText {
        Layout.fillWidth: true
        Layout.topMargin: 14
        wrapMode: Text.Wrap
        textFormat: Text.StyledText
        font.pixelSize: Appearance.font.pixelSize.smaller
        color: Appearance.colors.colOnSurfaceVariant
        linkColor: Appearance.colors.colPrimary
        text: Translation.tr("Umbra is based on %1, by end-4.").arg("<a href=\"https://github.com/end-4/dots-hyprland\">illogical-impulse</a>")
        onLinkActivated: link => Qt.openUrlExternally(link)
        PointingHandLinkHover {}
    }
}
