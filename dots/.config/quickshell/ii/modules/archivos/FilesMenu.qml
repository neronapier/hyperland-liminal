pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import Quickshell
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions

/**
 * Context menu. `items`: { text, icon, keys, run, enabled, danger, checked, items } or null for a separator.
 */
Menu {
    id: root
    property var items: []
    property string symbol: ""

    padding: 6
    margins: 8
    overlap: 4
    implicitWidth: {
        let w = 200;
        for (let i = 0; i < count; i++) w = Math.max(w, itemAt(i)?.implicitWidth ?? 0);
        return Math.min(w, 380) + leftPadding + rightPadding;
    }

    // Another window that takes the keyboard would leave it open
    Connections {
        target: root.parent?.Window.window ?? null
        function onActiveChanged() {
            if (!target.active) root.dismiss();
        }
    }

    function show(items, parent, x, y) {
        while (root.count > 0) {
            const sub = root.menuAt(0);
            if (sub) root.removeMenu(sub);
            else root.removeItem(root.itemAt(0));
        }
        root.fill(root, items);
        root.parent = parent;
        root.popup(parent, Translation.rightToLeft ? x - root.implicitWidth : x, y);
    }

    function fill(menu, items) {
        for (const i of items) {
            if (i === undefined || i === false) continue;
            if (i === null) menu.addItem(separator.createObject(menu.contentItem));
            else if (i.items) {
                const sub = Qt.createComponent("FilesMenu.qml").createObject(menu, { title: i.text, symbol: i.icon ?? "", enabled: i.items.length > 0 });
                sub.fill(sub, i.items);
                menu.addMenu(sub);
            } else menu.addItem(entry.createObject(menu.contentItem, { info: i }));
        }
    }

    background: Rectangle {
        implicitWidth: 200
        radius: Appearance.rounding.normal
        color: Appearance.m3colors.m3surfaceContainerHigh
        border.width: 1
        border.color: ColorUtils.applyAlpha(Appearance.colors.colOutlineVariant, 0.7)
        StyledRectangularShadow {
            target: parent
            z: -1
        }
    }

    enter: Transition {
        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 90 }
    }
    exit: Transition {
        NumberAnimation { property: "opacity"; from: 1; to: 0; duration: 70 }
    }

    delegate: Entry {} // For the submenus

    Component {
        id: entry
        Entry {}
    }
    Component {
        id: separator
        MenuSeparator {
            topPadding: 5
            bottomPadding: 5
            leftPadding: 8
            rightPadding: 8
            contentItem: Rectangle {
                implicitHeight: 1
                color: Appearance.colors.colOutlineVariant
                opacity: 0.6
            }
        }
    }

    component Entry: MenuItem {
        id: item
        property var info: null
        readonly property string symbol: subMenu?.symbol ?? info?.icon ?? ""
        readonly property bool danger: info?.danger ?? false
        readonly property color ink: danger ? Appearance.colors.colError : Appearance.colors.colOnLayer3
        text: subMenu?.title ?? info?.text ?? ""
        enabled: subMenu ? subMenu.enabled : (info?.enabled ?? true)
        checkable: false
        implicitHeight: 34
        implicitWidth: 12 + 20 + 12 + label.implicitWidth + 28 + (keys.visible ? keys.implicitWidth : 10) + 12
        padding: 0
        opacity: enabled ? 1 : 0.4
        arrow: null
        indicator: null
        onTriggered: info?.run?.()
        background: Rectangle {
            radius: Appearance.rounding.small
            color: item.highlighted && item.enabled ? (item.danger ? Appearance.colors.colErrorContainer : Appearance.colors.colLayer3Hover) : "transparent"
        }
        contentItem: Item {
            LayoutMirroring.enabled: Translation.rightToLeft
            LayoutMirroring.childrenInherit: true
            MaterialSymbol {
                id: glyph
                anchors.left: parent.left
                anchors.leftMargin: 12
                anchors.verticalCenter: parent.verticalCenter
                visible: !picture.visible
                text: item.info?.checked ? "check" : item.symbol
                iconSize: 20
                color: item.highlighted && item.danger ? Appearance.colors.colOnErrorContainer : item.danger ? item.ink : Appearance.colors.colOnSurfaceVariant
            }
            Image { // Of a program
                id: picture
                visible: (item.info?.image ?? "") !== ""
                anchors.left: parent.left
                anchors.leftMargin: 12
                anchors.verticalCenter: parent.verticalCenter
                width: 20
                height: 20
                asynchronous: true
                sourceSize: Qt.size(40, 40)
                source: visible ? Quickshell.iconPath(item.info.image, "application-x-executable") : ""
            }
            StyledText {
                id: label
                anchors.left: parent.left
                anchors.leftMargin: 44
                width: parent.width - 56 - (keys.visible ? keys.implicitWidth + 16 : item.subMenu ? 20 : 0)
                anchors.verticalCenter: parent.verticalCenter
                text: item.text
                textFormat: Text.PlainText
                elide: Text.ElideRight
                font.pixelSize: Appearance.font.pixelSize.small
                font.family: Appearance.font.family.main
                color: item.highlighted && item.danger ? Appearance.colors.colOnErrorContainer : item.ink
            }
            StyledText {
                id: keys
                visible: text !== ""
                anchors.right: parent.right
                anchors.rightMargin: 12
                anchors.verticalCenter: parent.verticalCenter
                text: item.info?.keys ?? ""
                font.pixelSize: Appearance.font.pixelSize.smaller
                font.family: Appearance.font.family.main
                color: Appearance.colors.colSubtext
            }
            MaterialSymbol {
                visible: item.subMenu !== null
                anchors.right: parent.right
                anchors.rightMargin: 8
                anchors.verticalCenter: parent.verticalCenter
                text: "chevron_right"
                iconSize: 18
                color: Appearance.colors.colSubtext
            }
        }
    }
}
