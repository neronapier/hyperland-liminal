import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** The programs of a category, or those found. */
Item {
    id: root
    property string category
    property string text
    readonly property bool searching: root.text.length > 0
    readonly property var items: command.result?.items ?? []
    readonly property bool loaded: command.loaded

    readonly property real side: Math.max(28, (width - 1080) / 2)

    signal opened(var program)

    function reload() {
        if (root.searching) command.ask(["liminal", "apps", "search", "--limit", "60", "--", root.text]);
        else if (root.category.length > 0) command.ask(["liminal", "apps", "search", "--category", root.category, "--", ""]);
    }
    function openFirst() {
        if (root.items.length > 0) root.opened(root.items[0]);
    }
    function focusList() {
        if (root.items.length > 0) grid.forceActiveFocus();
    }

    onCategoryChanged: Qt.callLater(root.reload)
    onTextChanged: Qt.callLater(root.reload)
    Connections {
        target: Programs
        function onChanged() { root.reload(); }
    }
    SystemCommand {
        id: command
        onDone: v => {
            Programs.learn(v?.items);
            if (v?.text !== grid.shownText) {
                grid.shownText = v?.text;
                grid.currentIndex = 0;
            }
        }
    }

    ColumnLayout {
        anchors.fill: parent
        anchors.topMargin: 24
        spacing: 18
        RowLayout {
            Layout.leftMargin: root.side
            Layout.rightMargin: root.side
            spacing: 12
            PageTitle {
                Layout.fillWidth: true
                text: root.searching ? Translation.tr("Results for “%1”").replace("%1", root.text) : Programs.categories[root.category]?.name ?? ""
            }
            StyledText {
                visible: root.items.length > 0
                // The search stops at the first 60, the best ones.
                text: root.searching && root.items.length === 60 ? Translation.tr("The best 60")
                    : Programs.count(root.items.length, Translation.tr("1 program"), Translation.tr("%1 programs"))
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        SettingNotice {
            Layout.leftMargin: root.side
            Layout.rightMargin: root.side
            error: true
            text: command.error
        }
        ProgramGrid {
            id: grid
            property var shownText
            Layout.fillWidth: true
            Layout.fillHeight: true
            side: root.side
            bottomMargin: 28
            model: root.items
            onOpened: program => root.opened(program)
        }
    }
    EmptyState {
        anchors.centerIn: parent
        visible: root.searching && root.loaded && !command.busy && root.items.length === 0
        icon: "search_off"
        title: Translation.tr("Nothing found")
        text: Translation.tr("Try another word, or its name in English. Only programs from the official repositories are shown.")
    }
}
