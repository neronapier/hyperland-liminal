pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** What is installed, by name or by what it takes up. */
Item {
    id: root
    property bool all: false
    property bool bySize: false
    readonly property var items: {
        const wanted = filter.text.trim().toLowerCase();
        const list = (command.result?.items ?? []).filter(i => wanted.length === 0 || i.name.toLowerCase().includes(wanted) || i.package.toLowerCase().includes(wanted));
        return root.bySize ? list.sort((a, b) => b.size - a.size) : list;
    }

    readonly property real side: Math.max(28, (width - 1080) / 2)

    signal opened(var program)
    signal removeAsked(var program)

    function reload() {
        command.ask(["liminal", "apps", "installed", ...(root.all ? ["--all"] : [])]);
    }
    Component.onCompleted: root.reload()
    onAllChanged: root.reload()
    Connections {
        target: Programs
        function onChanged() { root.reload(); }
    }
    SystemCommand {
        id: command
        onDone: v => Programs.learn(v?.items)
    }

    ColumnLayout {
        anchors { fill: parent; topMargin: 24 }
        spacing: 16

        RowLayout {
            Layout.leftMargin: root.side
            Layout.rightMargin: root.side
            spacing: 12
            PageTitle { text: Translation.tr("Installed") }
            StyledText {
                visible: command.loaded
                text: Programs.count(root.items.length, Translation.tr("1 program"), Translation.tr("%1 programs"))
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        SettingNotice {
            Layout.leftMargin: root.side
            Layout.rightMargin: root.side
            error: true
            text: command.error
        }
        Flow {
            Layout.fillWidth: true
            Layout.leftMargin: root.side
            Layout.rightMargin: root.side
            spacing: 8
            SettingField {
                id: filter
                width: Math.min(280, parent.width)
                placeholder: Translation.tr("Filter")
                input.Accessible.name: Translation.tr("Filter")
                Keys.onEscapePressed: text = ""
            }
            Choice {
                buttonText: root.bySize ? Translation.tr("Sorted by size") : Translation.tr("Sorted by name")
                symbol: "swap_vert"
                onClicked: root.bySize = !root.bySize
            }
            Choice {
                buttonText: Translation.tr("Show components too")
                symbol: root.all ? "check_box" : "check_box_outline_blank"
                Accessible.role: Accessible.CheckBox
                Accessible.checked: root.all
                onClicked: root.all = !root.all
            }
        }
        ListView {
            id: list
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            bottomMargin: 28
            model: root.items
            keyNavigationEnabled: true
            activeFocusOnTab: count > 0
            highlightMoveDuration: 0
            ScrollBar.vertical: StyledScrollBar {}
            Keys.onReturnPressed: root.opened(root.items[currentIndex])
            Keys.onEnterPressed: root.opened(root.items[currentIndex])
            Keys.onDeletePressed: if (!root.items[currentIndex].vital && !Programs.busy) root.removeAsked(root.items[currentIndex])
            delegate: ProgramRow {
                id: row
                required property var modelData
                required property int index
                width: list.width
                side: root.side - 12
                program: modelData
                current: list.activeFocus && ListView.isCurrentItem
                detail: Programs.size(modelData.size)
                onClicked: {
                    list.currentIndex = row.index;
                    root.opened(modelData);
                }
                SettingButton {
                    activeFocusOnTab: false
                    focusPolicy: Qt.NoFocus
                    symbol: row.modelData.vital ? "lock" : "delete"
                    enabled: !row.modelData.vital && !Programs.busy
                    tip: row.modelData.vital ? Translation.tr("It is part of the system") : Translation.tr("Remove")
                    onClicked: root.removeAsked(row.modelData)
                }
            }
        }
    }
    EmptyState {
        anchors.centerIn: parent
        visible: command.loaded && !command.busy && root.items.length === 0
        icon: "search_off"
        title: Translation.tr("Nothing found")
        text: Translation.tr("Nothing installed has that name.")
    }

    component Choice: SettingButton {
        implicitHeight: 40
    }
}
