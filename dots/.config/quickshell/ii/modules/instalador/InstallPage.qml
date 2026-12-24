import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

ColumnLayout {
    id: root

    property bool showLog: false
    function focusFirst() {
        logButton.forceActiveFocus(Qt.TabFocusReason);
    }

    spacing: 14

    Item {
        Layout.fillWidth: true
        Layout.fillHeight: true
        RepairSteps {
            anchors.fill: parent
            visible: Setup.repairing && !root.showLog
        }
        Slides {
            anchors.fill: parent
            visible: !Setup.repairing && !root.showLog
            playing: visible
        }
        LogView {
            anchors.fill: parent
            visible: root.showLog
        }
    }
    RowLayout {
        spacing: 14
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 8
            RowLayout {
                spacing: 12
                StyledText {
                    Layout.fillWidth: true
                    text: Setup.cancelling ? Translation.tr("Stopping and leaving the disks closed…") : Setup.stepCount > 0 ? Translation.tr("Step %1 of %2: %3").arg(Setup.step).arg(Setup.stepCount).arg(Setup.stepText) : Setup.stepText
                    color: Appearance.colors.colOnSurface
                    elide: Text.ElideRight
                }
                StyledText {
                    text: `${Setup.percent} %`
                    shouldUseNumberFont: true
                    font.features: ({ "tnum": 1 })
                    color: Appearance.colors.colOnSurface
                }
            }
            StyledProgressBar {
                Layout.fillWidth: true
                implicitHeight: 8
                valueBarHeight: 8
                value: Setup.percent / 100
                Accessible.name: Translation.tr("Progress")
            }
        }
        ActionButton {
            id: logButton
            symbol: !root.showLog ? "terminal" : Setup.repairing ? "checklist" : "slideshow"
            buttonText: root.showLog ? Translation.tr("Hide log") : Translation.tr("Show log")
            onClicked: root.showLog = !root.showLog
        }
    }
}
