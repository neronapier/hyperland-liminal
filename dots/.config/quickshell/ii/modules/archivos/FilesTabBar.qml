pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions

/**
 * Tabs. They only appear when there are several.
 */
Item {
    id: root
    required property var tabs
    required property int current
    signal choose(int index)
    signal closeTab(int index)
    signal add()
    signal dropped(var uris, string to, bool ours)
    implicitHeight: 40

    RowLayout {
        anchors.fill: parent
        spacing: 4
        Repeater {
            model: root.tabs
            RippleButton {
                id: button
                required property var modelData
                required property int index
                readonly property bool active: index === root.current
                Layout.fillWidth: true
                Layout.maximumWidth: 240
                implicitHeight: 34
                padding: 0
                buttonRadius: Appearance.rounding.small
                pointingHandCursor: false
                focusPolicy: Qt.TabFocus
                colBackground: active ? Appearance.colors.colLayer1 : ColorUtils.transparentize(Appearance.colors.colLayer1Hover, 1)
                Accessible.name: modelData.title
                downAction: () => root.choose(index)
                middleClickAction: () => root.closeTab(index)
                contentItem: RowLayout {
                    spacing: 8
                    MaterialSymbol {
                        Layout.leftMargin: 12
                        text: button.modelData.isTrash ? "delete" : button.modelData.isRecent ? "schedule" : button.modelData.uri === FilesEngine.home ? "home" : "folder"
                        iconSize: 18
                        fill: button.active ? 1 : 0
                        color: button.active ? Appearance.colors.colPrimary : Appearance.colors.colSubtext
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: button.modelData.title
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        font.pixelSize: Appearance.font.pixelSize.smallie
                        font.family: Appearance.font.family.main
                        color: button.active ? Appearance.colors.colOnLayer1 : Appearance.colors.colSubtext
                    }
                    FilesButton {
                        Layout.rightMargin: 4
                        implicitWidth: 26
                        implicitHeight: 26
                        symbol: "close"
                        iconSize: 16
                        tip: Translation.tr("Close tab")
                        focusPolicy: Qt.NoFocus
                        onClicked: root.closeTab(button.index)
                    }
                }
                DropArea {
                    id: tabDrop
                    anchors.fill: parent
                    keys: ["text/uri-list"]
                    onDropped: drop => {
                        const ours = FilesEngine.dragging;
                        const uris = ours ? ours.uris : drop.getDataAsString("text/uri-list").split(/\r?\n/).filter(u => u.startsWith("file:"));
                        const to = button.modelData.uri;
                        if (uris.length === 0 || ours?.from === to || button.modelData.isRecent) {
                            drop.accepted = false;
                            return;
                        }
                        drop.accept(Qt.CopyAction);
                        root.dropped(uris, to, ours !== null && drop.proposedAction !== Qt.CopyAction);
                    }
                    Timer { // Waiting on a tab opens it
                        running: tabDrop.containsDrag && !button.active
                        interval: 600
                        onTriggered: root.choose(button.index)
                    }
                }
            }
        }
        FilesButton {
            symbol: "add"
            tip: Translation.tr("New tab") + "  Ctrl+T"
            onClicked: root.add()
        }
        Item { Layout.fillWidth: true }
    }
}
