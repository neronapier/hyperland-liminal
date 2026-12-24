pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** Three well-known programs in large and a few more of each kind. */
StyledFlickable {
    id: root
    readonly property var featured: Programs.explore?.featured ?? []
    readonly property var spotlight: root.featured.filter(p => p.installed.length === 0).slice(0, 3)
    readonly property real contentWidthInside: Math.min(root.width - 56, 1080)
    readonly property int columns: Math.max(1, Math.floor((root.contentWidthInside + 12) / 292))
    readonly property var groups: Object.keys(Programs.categories).map(k => ({
        key: k,
        count: (Programs.explore?.categories ?? []).find(c => c.key === k)?.count ?? 0,
        programs: root.featured.filter(p => p.category === k && !root.spotlight.includes(p)).slice(0, root.columns)
    })).filter(g => g.programs.length > 0)

    signal opened(var program)
    signal categoryOpened(string key)

    clip: true
    contentHeight: column.implicitHeight + 64

    // What has the keyboard is always in sight.
    readonly property Item focused: Window.activeFocusItem
    onFocusedChanged: {
        for (let i = root.focused; i; i = i.parent) {
            if (i !== column) continue;
            const y = root.focused.mapToItem(root.contentItem, 0, 0).y;
            if (y < root.contentY + 12) root.contentY = Math.max(0, y - 56);
            else if (y + root.focused.height > root.contentY + root.height - 12)
                root.contentY = Math.min(root.contentHeight - root.height, y + root.focused.height - root.height + 28);
            return;
        }
    }

    ColumnLayout {
        id: column
        y: 24
        anchors.horizontalCenter: parent.horizontalCenter
        width: root.contentWidthInside
        spacing: 28

        PageTitle { text: Translation.tr("Explore") }

        GridLayout {
            visible: root.spotlight.length === 3
            Layout.fillWidth: true
            columns: root.contentWidthInside < 640 ? 1 : 3
            columnSpacing: 12
            rowSpacing: 12
            uniformCellWidths: true
            Repeater {
                model: root.spotlight
                Spotlight {}
            }
        }

        Repeater {
            model: root.groups
            ColumnLayout {
                id: group
                required property var modelData
                Layout.fillWidth: true
                spacing: 10
                RowLayout {
                    Layout.fillWidth: true
                    StyledText {
                        Layout.fillWidth: true
                        text: Programs.categories[group.modelData.key].name
                        font.pixelSize: Appearance.font.pixelSize.larger
                        font.weight: Font.DemiBold
                        color: Appearance.colors.colOnLayer1
                        Accessible.role: Accessible.Heading
                        Accessible.name: text
                    }
                    SettingButton {
                        Layout.rightMargin: -16 // The text ends where the cards do
                        colBackground: "transparent"
                        colBackgroundHover: Appearance.colors.colLayer3Hover
                        colText: Appearance.colors.colPrimary
                        buttonText: Translation.tr("See all %1").replace("%1", group.modelData.count)
                        onClicked: root.categoryOpened(group.modelData.key)
                    }
                }
                GridLayout {
                    Layout.fillWidth: true
                    columns: root.columns
                    columnSpacing: 12
                    rowSpacing: 12
                    uniformCellWidths: true
                    Repeater {
                        model: group.modelData.programs
                        ProgramTile {
                            required property var modelData
                            Layout.fillWidth: true
                            program: modelData
                            onClicked: root.opened(modelData)
                        }
                    }
                    // A row that is not full keeps the width of the others.
                    Repeater {
                        model: Math.max(0, root.columns - group.modelData.programs.length)
                        Item { Layout.fillWidth: true }
                    }
                }
            }
        }
    }

    component Spotlight: Button {
        id: card
        required property var modelData
        required property int index
        readonly property color colBack: [Appearance.colors.colPrimaryContainer, Appearance.colors.colSecondaryContainer, Appearance.colors.colTertiaryContainer][card.index]
        readonly property color colFront: [Appearance.colors.colOnPrimaryContainer, Appearance.colors.colOnSecondaryContainer, Appearance.colors.colOnTertiaryContainer][card.index]
        readonly property color colHover: [Appearance.colors.colPrimaryContainerHover, Appearance.colors.colSecondaryContainerHover, Appearance.colors.colTertiaryContainerHover][card.index]
        Layout.fillWidth: true
        implicitHeight: 176
        padding: 18
        Accessible.name: card.modelData.name
        Accessible.description: card.modelData.summary
        Keys.onReturnPressed: card.click()
        Keys.onEnterPressed: card.click()
        onClicked: root.opened(card.modelData)
        HoverHandler { cursorShape: Qt.PointingHandCursor }
        background: Rectangle {
            radius: Appearance.rounding.large
            color: card.hovered ? card.colHover : card.colBack
            Behavior on color {
                animation: Appearance.animation.elementMoveFast.colorAnimation.createObject(this)
            }
            FocusRing { target: card; radius: parent.radius + 2 }
        }
        contentItem: ColumnLayout {
            spacing: 2
            ProgramIcon {
                icon: card.modelData.icon
                name: card.modelData.name
                size: 64
            }
            Item { Layout.fillHeight: true }
            StyledText {
                Layout.fillWidth: true
                text: card.modelData.name
                textFormat: Text.PlainText
                font.family: Appearance.font.family.title
                font.pixelSize: Appearance.font.pixelSize.title
                font.variableAxes: Appearance.font.variableAxes.title
                color: card.colFront
                elide: Text.ElideRight
            }
            StyledText {
                Layout.fillWidth: true
                text: card.modelData.summary
                textFormat: Text.PlainText
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: card.colFront
                elide: Text.ElideRight
            }
        }
    }
}
