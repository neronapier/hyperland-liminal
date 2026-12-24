pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs
import qs.services
import qs.modules.common
import qs.modules.common.functions
import qs.modules.waffle.looks
import qs.modules.waffle.startMenu

RowLayout {
    id: root
    property StartMenuContext context

    WPanelIconButton {
        implicitWidth: 36
        implicitHeight: 36
        iconSize: 24
        iconName: "arrow-left"
        onClicked: LauncherSearch.query = ""
        Accessible.name: Translation.tr("Back")
    }
    ListView {
        id: tagListView
        Layout.fillWidth: true
        Layout.fillHeight: true
        orientation: Qt.Horizontal
        spacing: 4
        model: root.context.categories
        clip: true
        delegate: WBorderedButton {
            id: tagButton
            Accessible.name: tagButton.modelData.name
            required property var modelData
            border.width: 1
            radius: height / 2
            implicitWidth: tagButtonText.implicitWidth + 12 * 2
            implicitHeight: 32
            checked: {
                if (modelData.prefix != "") {
                    return LauncherSearch.query.startsWith(modelData.prefix);
                } else {
                    return !tagListView.model.some(i => (i.prefix != "" && LauncherSearch.query.startsWith(i.prefix)));
                }
            }
            contentItem: Item {
                WText {
                    id: tagButtonText
                    anchors.centerIn: parent
                    color: tagButton.fgColor
                    text: tagButton.modelData.name
                    font.pixelSize: Looks.font.pixelSize.large
                }
            }
            onClicked: LauncherSearch.ensurePrefix(tagButton.modelData.prefix)
        }
    }
    WPanelIconButton {
        id: optionsButton
        Accessible.name: Translation.tr("Options")
        implicitWidth: 36
        implicitHeight: 36
        iconSize: 24
        iconName: "more-horizontal"

        onClicked: accountsMenu.open()

        WMenu {
            id: accountsMenu
            x: optionsButton.mirrored ? -10 : -accountsMenu.implicitWidth + optionsButton.implicitWidth + 10
            y: optionsButton.height
            downDirection: true
            Action {
                icon.name: "people-settings"
                text: Translation.tr("Manage accounts")
                onTriggered: {
                    UserOrder.run(Config.options.apps.manageUser)
                    GlobalStates.searchOpen = false;
                }
            }
        }
    }
}
