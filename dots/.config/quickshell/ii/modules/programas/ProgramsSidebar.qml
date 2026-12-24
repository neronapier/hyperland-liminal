pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** Search, places and categories. `compact` leaves only the icons. */
Item {
    id: root
    property bool compact: false
    property string current
    property alias text: search.text

    signal opened(string page)
    signal expandRequested()
    /** Enter in the search, and the arrow to go down to the results. */
    signal accepted()
    signal listAsked()

    function focusSearch() {
        if (root.compact) root.expandRequested();
        Qt.callLater(search.focusInput);
    }

    component Entry: Button {
        id: entry
        property string page
        property string symbol
        property string label
        property int badge: 0
        readonly property bool active: root.current === entry.page
        Layout.fillWidth: true
        implicitHeight: 40
        activeFocusOnTab: true
        Accessible.name: entry.label
        Accessible.description: entry.badge > 0 ? String(entry.badge) : ""
        Keys.onReturnPressed: entry.click()
        Keys.onEnterPressed: entry.click()
        onClicked: root.opened(entry.page)
        HoverHandler { cursorShape: Qt.PointingHandCursor }
        background: Rectangle {
            radius: Appearance.rounding.small
            color: entry.active ? Appearance.colors.colSecondaryContainer
                : entry.down ? Appearance.colors.colLayer1Active
                : entry.hovered ? Appearance.colors.colLayer1Hover : "transparent"
            FocusRing { target: entry; anchors.margins: 0; radius: parent.radius }
        }
        contentItem: Item {
            MaterialSymbol {
                anchors { left: parent.left; leftMargin: root.compact ? (parent.width - width) / 2 : 6; verticalCenter: parent.verticalCenter }
                text: entry.symbol
                iconSize: 22
                fill: entry.active ? 1 : 0
                color: entry.active ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnSurfaceVariant
            }
            StyledText {
                visible: !root.compact
                anchors { left: parent.left; leftMargin: 40; right: badgeItem.visible ? badgeItem.left : parent.right; rightMargin: 6; verticalCenter: parent.verticalCenter }
                text: entry.label
                elide: Text.ElideRight
                font.weight: entry.active ? Font.DemiBold : Font.Normal
                color: entry.active ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnLayer0
            }
            Rectangle {
                id: badgeItem
                visible: entry.badge > 0
                anchors { right: parent.right; rightMargin: root.compact ? -4 : 2; verticalCenter: parent.verticalCenter; verticalCenterOffset: root.compact ? -10 : 0 }
                implicitWidth: root.compact ? 8 : Math.max(22, badgeText.implicitWidth + 12)
                implicitHeight: root.compact ? 8 : 22
                radius: height / 2
                color: Appearance.colors.colPrimary
                StyledText {
                    id: badgeText
                    visible: !root.compact
                    anchors.centerIn: parent
                    text: entry.badge
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    font.weight: Font.DemiBold
                    color: Appearance.colors.colOnPrimary
                }
            }
        }
        StyledToolTip {
            extraVisibleCondition: root.compact
            text: entry.label
        }
    }

    ColumnLayout {
        anchors.fill: parent
        spacing: 10

        SettingField {
            id: search
            visible: !root.compact
            Layout.rightMargin: 6
            placeholder: Translation.tr("Search programs")
            input.leftPadding: Translation.rightToLeft ? 14 : 40
            input.rightPadding: Translation.rightToLeft ? 40 : 14
            input.Accessible.name: Translation.tr("Search programs")
            onAccepted: root.accepted()
            Keys.onDownPressed: root.listAsked()
            Keys.onEscapePressed: search.text = ""
            MaterialSymbol {
                parent: search.input
                anchors { left: parent.left; leftMargin: 12; verticalCenter: parent.verticalCenter }
                text: "search"
                iconSize: 20
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        SettingButton {
            visible: root.compact
            Layout.alignment: Qt.AlignHCenter
            symbol: "search"
            tip: Translation.tr("Search programs")
            onClicked: root.focusSearch()
        }

        StyledFlickable {
            id: list
            Layout.fillWidth: true
            Layout.fillHeight: true
            clip: true
            contentHeight: column.implicitHeight + 12
            readonly property Item focused: Window.activeFocusItem
            onFocusedChanged: {
                if (!focused || !(focused instanceof Button)) return;
                const y = focused.mapToItem(contentItem, 0, 0).y;
                if (y < 0 || y > contentHeight) return;
                if (y < contentY) contentY = Math.max(0, y - 8);
                else if (y + focused.height > contentY + height) contentY = Math.max(0, Math.min(contentHeight - height, y + focused.height - height + 8));
            }

            ColumnLayout {
                id: column
                width: list.width - (root.compact ? 0 : 6)
                spacing: 2

                Entry { page: "explore"; symbol: "explore"; label: Translation.tr("Explore") }
                Entry { page: "installed"; symbol: "apps"; label: Translation.tr("Installed") }
                Entry { page: "updates"; symbol: "upgrade"; label: Translation.tr("Updates"); badge: Programs.updateCount }
                Entry { page: "copies"; symbol: "history"; label: Translation.tr("System copies") }

                StyledText {
                    visible: !root.compact
                    Layout.topMargin: 14
                    Layout.bottomMargin: 4
                    Layout.leftMargin: 14
                    text: Translation.tr("Categories")
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    font.weight: Font.DemiBold
                    color: Appearance.colors.colOnSurfaceVariant
                }
                Rectangle {
                    visible: root.compact
                    Layout.fillWidth: true
                    Layout.margins: 8
                    implicitHeight: 1
                    color: Appearance.colors.colOutlineVariant
                }
                Repeater {
                    model: Object.keys(Programs.categories)
                    Entry {
                        required property string modelData
                        page: `category/${modelData}`
                        symbol: Programs.categories[modelData].icon
                        label: Programs.categories[modelData].name
                    }
                }
            }
        }
    }
}
