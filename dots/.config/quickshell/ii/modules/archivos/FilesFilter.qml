import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * Leaves in sight only what has these words, here or also in the subfolders.
 */
RowLayout {
    id: root
    required property FilesTab tab
    required property FilesView view
    signal activate(var rows)
    visible: root.tab?.filtering ?? false
    spacing: 8

    /** To write from here on; with `all`, what there was is replaced. */
    function start(all) {
        filterField.forceActiveFocus();
        if (all) filterField.selectAll();
    }

    FilesField {
        id: filterField
        Layout.fillWidth: true
        placeholderText: root.tab?.deep ? Translation.tr("Search here and in the subfolders") : Translation.tr("Filter this folder")
        leftPadding: Translation.rightToLeft ? 12 : 40
        rightPadding: Translation.rightToLeft ? 40 : 12
        onTextEdited: root.tab.setFilter(text, root.tab.deep)
        onAccepted: {
            if (root.tab.order.length === 0) return;
            if (root.tab.selection.size === 0) root.tab.selectOnly(0);
            const only = root.tab.order.length === 1 && !root.tab.loading ? root.tab.selectedRows() : [];
            root.view.byKeyboard = true;
            root.view.forceActiveFocus();
            if (only.length === 1) root.activate(only);
        }
        Keys.onEscapePressed: {
            root.tab.closeFilter();
            root.view.forceActiveFocus();
        }
        Keys.onDownPressed: {
            if (root.tab.order.length === 0) return;
            if (root.tab.selection.size === 0) root.tab.selectOnly(0);
            root.view.byKeyboard = true;
            root.view.forceActiveFocus();
        }
        MaterialSymbol {
            anchors { left: parent.left; leftMargin: 12; verticalCenter: parent.verticalCenter }
            text: "search"
            iconSize: 20
            color: Appearance.colors.colSubtext
        }
        Connections {
            target: root.tab
            function onFilterChanged() {
                if (filterField.text !== root.tab.filter) filterField.text = root.tab.filter;
            }
        }
        Connections {
            target: root
            function onTabChanged() {
                filterField.text = root.tab?.filter ?? "";
            }
        }
    }
    Row {
        visible: root.tab?.isFolder ?? false
        spacing: 2
        SelectionGroupButton {
            leftmost: true
            buttonText: Translation.tr("This folder")
            toggled: !(root.tab?.deep ?? false)
            onClicked: {
                root.tab.setFilter(root.tab.filter, false);
                filterField.forceActiveFocus();
            }
        }
        SelectionGroupButton {
            rightmost: true
            buttonText: Translation.tr("Subfolders too")
            toggled: root.tab?.deep ?? false
            onClicked: {
                root.tab.setFilter(root.tab.filter, true);
                filterField.forceActiveFocus();
            }
        }
    }
    FilesButton {
        symbol: "close"
        tip: Translation.tr("Close") + "  Esc"
        onClicked: {
            root.tab.closeFilter();
            root.view.forceActiveFocus();
        }
    }
}
