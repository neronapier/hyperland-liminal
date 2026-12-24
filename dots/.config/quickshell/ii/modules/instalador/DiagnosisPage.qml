pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/** What is wrong with the system, what is going to be done, and whether to go back to an earlier copy. */
ColumnLayout {
    id: root

    readonly property var report: Repair.report
    readonly property bool canNext: root.report?.possible ?? false
    readonly property string hint: root.canNext ? Translation.tr("Your files and your settings are left as they are.") : ""
    readonly property string hintKind: "ok"
    readonly property var copies: root.report?.copies ?? []

    function focusFirst() {
        if (!choice.visible)
            return false; // What comes next is the button
        choice.forceActiveFocus(Qt.TabFocusReason);
        return true;
    }

    spacing: 0

    PageTitle {
        Layout.fillWidth: true
        text: Repair.faults.length > 0 ? Translation.tr("This is what stops it from starting well") : Translation.tr("No fault was found")
    }
    StyledText {
        Layout.fillWidth: true
        Layout.topMargin: 6
        wrapMode: Text.Wrap
        color: Appearance.colors.colOnSurfaceVariant
        text: !root.canNext ? Translation.tr("It cannot be repaired from here without risking your files.")
            : Repair.faults.length > 0 ? Translation.tr("Nothing has been changed yet. Look at what will be done and press Repair.")
            : Translation.tr("What makes it start seems right. If it does not start anyway, it can be made again: it does no harm.")
    }

    component Panel: Rectangle {
        id: panel
        property string title: ""
        default property alias content: inner.data
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.preferredWidth: 1
        implicitHeight: inner.implicitHeight + 36
        radius: Appearance.rounding.normal
        color: Appearance.colors.colLayer1
        border.width: flick.activeFocus ? 2 : 0
        border.color: Appearance.colors.colPrimary
        Flickable {
            id: flick
            anchors.fill: parent
            anchors.margins: 18
            anchors.rightMargin: 8
            clip: true
            contentHeight: inner.implicitHeight
            boundsBehavior: Flickable.StopAtBounds
            activeFocusOnTab: contentHeight > height
            Keys.onDownPressed: contentY = Math.min(contentHeight - height, contentY + 60)
            Keys.onUpPressed: contentY = Math.max(0, contentY - 60)
            ScrollBar.vertical: StyledScrollBar { policy: flick.contentHeight > flick.height ? ScrollBar.AlwaysOn : ScrollBar.AlwaysOff }
            ColumnLayout {
                id: inner
                width: flick.width - 10
                spacing: 12
                StyledText {
                    Layout.bottomMargin: 2
                    text: panel.title
                    font.weight: Font.DemiBold
                    color: Appearance.colors.colOnSurface
                }
            }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.maximumHeight: Math.max(wrong.implicitHeight, todo.visible ? todo.implicitHeight : 0, 120)
        Layout.topMargin: 20
        spacing: 12

        Panel {
            id: wrong
            title: [root.report?.computer, root.report?.loader].filter(t => t).join(" · ")
            Repeater {
                model: root.report?.problems ?? []
                Hint {
                    required property var modelData
                    Layout.fillWidth: true
                    kind: ({ fault: "warn", danger: "danger" })[modelData.level] ?? "info"
                    text: modelData.text
                    textColor: modelData.level === "note" ? Appearance.colors.colOnSurfaceVariant : modelData.level === "danger" ? Appearance.colors.colError : Appearance.colors.colOnSurface
                }
            }
            Repeater { // What was looked at and is right, when there is nothing else to say
                model: (root.report?.problems ?? []).length > 0 ? [] : [
                    Translation.tr("The kernel and its startup image are whole and of this computer."),
                    Translation.tr("The boot loader and its menu lead to this system."),
                    Translation.tr("The computer has it in its startup list."),
                    Translation.tr("The files of the main programs are all there.")
                ]
                Hint {
                    required property string modelData
                    Layout.fillWidth: true
                    kind: "ok"
                    text: modelData
                }
            }
        }
        Panel {
            id: todo
            visible: root.canNext
            title: Translation.tr("What will be done")
            Repeater {
                model: [...(Repair.copy ? [Translation.tr("Go back to the chosen copy of the system. What there is now is kept as another copy")] : []), ...(root.report?.steps ?? [])]
                RowLayout {
                    id: line
                    required property string modelData
                    required property int index
                    spacing: 10
                    StyledText {
                        Layout.alignment: Qt.AlignTop
                        Layout.preferredWidth: 14
                        text: line.index + 1
                        font.pixelSize: Appearance.font.pixelSize.smallie
                        font.weight: Font.DemiBold
                        font.features: ({ "tnum": 1 })
                        color: Appearance.colors.colPrimary
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: line.modelData
                        textFormat: Text.PlainText
                        font.pixelSize: Appearance.font.pixelSize.smallie
                        lineHeight: 1.1
                        color: Appearance.colors.colOnSurfaceVariant
                        wrapMode: Text.Wrap
                    }
                }
            }
        }
    }

    RowLayout {
        Layout.fillWidth: true
        Layout.topMargin: 14
        visible: root.canNext && root.copies.length > 0
        spacing: 14
        ColumnLayout {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            spacing: 1
            StyledText {
                Layout.fillWidth: true
                text: Translation.tr("Programs and system")
                font.weight: Font.DemiBold
                color: Appearance.colors.colOnSurface
            }
            StyledText {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
                text: root.report?.suggested && !Repair.copy ? Translation.tr("If it still fails after repairing it, go back to an earlier copy. Your files do not change.") : Translation.tr("They can go back to how they were at another moment. Your files do not change.")
            }
        }
        Choice {
            id: choice
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            symbol: "history"
            options: [
                { key: "", name: Translation.tr("Leave them as they are"), icon: "check" },
                ...root.copies.map(c => ({ key: c.id, name: Repair.copyName(c), icon: "history" }))
            ]
            value: Repair.copy
            onChosen: key => Repair.copy = key
        }
    }
    Item { // The panels are as tall as what they say, and shrink before pushing the rest out
        Layout.fillHeight: true
        Layout.preferredHeight: 0
    }
}
