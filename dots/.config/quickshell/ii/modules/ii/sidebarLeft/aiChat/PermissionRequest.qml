pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions

/** What the AI asks permission for, exactly as it will be done: plain, whole and with nothing hidden. */
Rectangle {
    id: root
    required property var messageData
    readonly property var request: messageData?.request ?? null
    readonly property bool isSetting: request?.key !== undefined
    readonly property bool isReading: request?.settings !== undefined

    implicitHeight: content.implicitHeight + 24
    radius: Appearance.rounding.small
    color: Appearance.colors.colLayer2
    border.width: 1
    border.color: Appearance.colors.colPrimary

    component Exact: Rectangle {
        id: exact
        property string label: ""
        property string value: ""
        Layout.fillWidth: true
        implicitHeight: lines.implicitHeight + 16
        radius: Appearance.rounding.verysmall
        color: Appearance.colors.colSurfaceContainerHighest
        ColumnLayout {
            id: lines
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 8 }
            spacing: 2
            StyledText {
                visible: exact.label !== ""
                text: exact.label
                font.pixelSize: Appearance.font.pixelSize.smaller
                color: Appearance.colors.colSubtext
            }
            StyledText {
                Layout.fillWidth: true
                text: StringUtils.withNothingHidden(exact.value)
                textFormat: Text.PlainText
                wrapMode: Text.WrapAnywhere
                font.family: Appearance.font.family.monospace
                font.pixelSize: Appearance.font.pixelSize.small
                color: Appearance.colors.colOnSurface
            }
        }
    }

    ColumnLayout {
        id: content
        anchors { left: parent.left; right: parent.right; top: parent.top; margins: 12 }
        spacing: 8
        StyledText {
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: root.isReading ? Translation.tr("The AI wants to read the settings of the desktop") : root.isSetting ? Translation.tr("The AI wants to change an option") : Translation.tr("The AI wants to run this command")
            font.weight: Font.DemiBold
            color: Appearance.colors.colOnLayer2
        }
        StyledText {
            visible: root.isReading
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            text: Translation.tr("They will be sent to %1 (%2), without passwords, folders, addresses nor your city").arg(Ai.getModel()?.name ?? "").arg(StringUtils.getDomain(Ai.getModel()?.endpoint ?? "") ?? "")
            font.pixelSize: Appearance.font.pixelSize.small
            color: Appearance.colors.colOnLayer2
        }
        Exact {
            visible: !root.isSetting && !root.isReading
            value: root.request?.command ?? ""
        }
        Exact {
            visible: root.isSetting
            label: Translation.tr("Option")
            value: root.request?.key ?? ""
        }
        Exact {
            visible: root.isSetting
            label: Translation.tr("Now")
            value: root.request?.before ?? ""
        }
        Exact {
            visible: root.isSetting
            label: Translation.tr("It would be")
            value: root.request?.value ?? ""
        }
        ButtonGroup {
            Layout.alignment: Qt.AlignRight
            GroupButton {
                contentItem: StyledText {
                    text: Translation.tr("Reject")
                    font.pixelSize: Appearance.font.pixelSize.small
                    color: Appearance.colors.colOnLayer2
                }
                onClicked: Ai.rejectRequest(root.messageData)
            }
            GroupButton {
                toggled: true
                enabled: root.isSetting || root.isReading || !Ai.commandRunning
                contentItem: StyledText {
                    text: Translation.tr("Approve")
                    font.pixelSize: Appearance.font.pixelSize.small
                    color: Appearance.colors.colOnPrimary
                }
                onClicked: Ai.approveRequest(root.messageData)
            }
        }
    }
}
