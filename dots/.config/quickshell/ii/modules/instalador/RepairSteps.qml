pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/** The steps of a repair as they are done, instead of the pictures of an installation: it is short, and what matters is this. */
Item {
    id: root
    ColumnLayout {
        anchors.centerIn: parent
        width: Math.min(parent.width, 560)
        spacing: 0
        PageTitle {
            Layout.fillWidth: true
            text: Translation.tr("Repairing your system")
        }
        StyledText {
            Layout.fillWidth: true
            Layout.topMargin: 6
            Layout.bottomMargin: 24
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
            text: Translation.tr("It takes a couple of minutes. Do not turn off the computer or take out the USB drive.")
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.alignment: Qt.AlignTop
            spacing: 0
            Repeater {
                model: Setup.steps
                RowLayout {
                    id: line
                    required property string modelData
                    required property int index
                    readonly property bool current: index === Setup.steps.length - 1
                    Layout.fillWidth: true
                    Layout.minimumHeight: 40
                    spacing: 14
                    Item {
                        implicitWidth: 26
                        implicitHeight: 26
                        MaterialLoadingIndicator {
                            anchors.centerIn: parent
                            visible: line.current
                            loading: visible
                            implicitSize: 26
                        }
                        MaterialSymbol {
                            anchors.centerIn: parent
                            visible: !line.current
                            text: "check_circle"
                            fill: 1
                            iconSize: 24
                            color: Appearance.colors.colPrimary
                        }
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: line.modelData
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        font.weight: line.current ? Font.DemiBold : Font.Normal
                        color: line.current ? Appearance.colors.colOnSurface : Appearance.colors.colOnSurfaceVariant
                    }
                }
            }
        }
        Item { // Room for the six that there can be: that way nothing moves as they arrive
            implicitHeight: Math.max(0, 6 - Setup.steps.length) * 40
        }
    }
}
