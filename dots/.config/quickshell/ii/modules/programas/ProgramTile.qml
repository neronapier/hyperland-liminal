import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** A program in a grid: opens its page. */
Button {
    id: root
    required property var program
    /** In a grid, the one that the arrow keys have reached. */
    property bool current: false
    readonly property bool flathub: root.program.repo === "flathub"

    implicitHeight: 84
    padding: 14
    Accessible.name: root.program.name
    Accessible.description: root.flathub ? `Flathub. ${root.program.summary}` : root.program.summary
    Keys.onReturnPressed: root.click()
    Keys.onEnterPressed: root.click()
    HoverHandler { cursorShape: Qt.PointingHandCursor }

    background: Rectangle {
        radius: Appearance.rounding.normal
        color: root.down ? Appearance.colors.colLayer3Active : root.hovered ? Appearance.colors.colLayer3Hover : Appearance.colors.colSurfaceContainerHigh
        Behavior on color {
            animation: Appearance.animation.elementMoveFast.colorAnimation.createObject(this)
        }
        FocusRing {
            target: root
            visible: root.visualFocus || root.current
            anchors.margins: 0
            radius: parent.radius
        }
    }
    contentItem: RowLayout {
        spacing: 14
        ProgramIcon {
            icon: root.program.icon
            name: root.program.name
            program: root.program.id.length > 0
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 1
            RowLayout {
                spacing: 8
                StyledText {
                    Layout.fillWidth: true
                    text: root.program.name
                    textFormat: Text.PlainText
                    font.weight: Font.DemiBold
                    color: Appearance.colors.colOnSurface
                    elide: Text.ElideRight
                }
                StyledText { // The rest are from the system
                    visible: root.flathub
                    text: "Flathub"
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    color: Appearance.colors.colOnSurfaceVariant
                }
            }
            StyledText {
                Layout.fillWidth: true
                text: root.program.summary
                textFormat: Text.PlainText
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
                wrapMode: Text.Wrap
                maximumLineCount: 2
                elide: Text.ElideRight
            }
        }
        MaterialSymbol {
            visible: root.program.installed.length > 0
            Layout.alignment: Qt.AlignTop
            text: "check_circle"
            iconSize: 18
            fill: 1
            color: Appearance.colors.colPrimary
            Accessible.name: Translation.tr("Installed")
        }
    }
}
