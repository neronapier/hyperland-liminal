import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Widgets
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system

/**
 * Chooses the screen or the window that another program will see. The answer is the exit code: 10 plus the
 * place in the list; closing the window shares nothing.
 */
ToolWindow {
    id: root
    title: Translation.tr("Share the screen")
    subheading: Translation.tr("Choose what the other program will see")
    readonly property var screens: root.place.screens ?? []
    readonly property var windows: root.place.windows ?? []

    width: 480
    height: Math.min(640, bar + column.implicitHeight + 26)
    readonly property int bar: 52
    minimumWidth: 360
    minimumHeight: 240

    function choose(index: int) {
        Qt.exit(10 + index);
    }

    StyledFlickable {
        id: flick
        anchors { fill: parent; topMargin: 8; leftMargin: 14; rightMargin: 14 }
        clip: true
        contentHeight: column.implicitHeight + 16
        focus: true
        Keys.onEscapePressed: root.close()

        ColumnLayout {
            id: column
            width: parent.width
            spacing: 16

            SettingGroup {
                title: Translation.tr("Screens")
                Repeater {
                    model: root.screens
                    SettingRow {
                        id: screenRow
                        required property var modelData
                        required property int index
                        icon: "monitor"
                        title: root.screens.length === 1 ? Translation.tr("The whole screen") : modelData.name
                        subtitle: modelData.size
                        clickable: true
                        onClicked: root.choose(index)
                        Component.onCompleted: if (index === 0) forceActiveFocus()
                    }
                }
            }
            SettingGroup {
                visible: root.windows.length > 0
                title: Translation.tr("Windows")
                Repeater {
                    model: root.windows
                    SettingRow {
                        id: windowRow
                        required property var modelData
                        required property int index
                        leading: IconImage {
                            implicitSize: 24
                            source: Quickshell.iconPath(AppSearch.guessIcon(windowRow.modelData.app), "application-x-executable")
                        }
                        title: modelData.title || modelData.app
                        clickable: true
                        onClicked: root.choose(root.screens.length + index)
                    }
                }
            }
        }
    }
}
