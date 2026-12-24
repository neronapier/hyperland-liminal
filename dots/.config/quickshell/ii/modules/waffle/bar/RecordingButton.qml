import QtQuick
import qs.services
import qs.modules.common
import qs.modules.waffle.looks

/**
 * The recording in progress. It stops with a click.
 */
BarButton {
    id: root

    visible: Privacy.recording !== null
    Accessible.name: Translation.tr("Stop recording")
    Accessible.description: Privacy.recordingDescription
    onClicked: Privacy.stopRecording()

    contentItem: Item {
        implicitWidth: content.implicitWidth
        implicitHeight: content.implicitHeight
        Row {
            id: content
            anchors.centerIn: parent
            spacing: 6

            Rectangle {
                anchors.verticalCenter: parent.verticalCenter
                implicitWidth: 20
                implicitHeight: 20
                radius: height / 2
                color: Looks.colors.danger
                FluentIcon {
                    anchors.centerIn: parent
                    icon: "stop"
                    filled: true
                    implicitSize: 12
                    color: "#FFFFFF"
                }
            }
            WText {
                id: time
                anchors.verticalCenter: parent.verticalCenter
                width: size.advanceWidth // The rest does not move with each second
                horizontalAlignment: Text.AlignRight
                text: Privacy.time
                font.features: ({ "tnum": 1 })
                Accessible.ignored: true
                TextMetrics {
                    id: size
                    font: time.font
                    text: Privacy.time.replace(/\d/g, "0")
                }
            }
            FluentIcon {
                anchors.verticalCenter: parent.verticalCenter
                visible: Privacy.recording?.mic ?? false
                icon: "mic"
                filled: true
                implicitSize: 16
            }
            WText {
                anchors.verticalCenter: parent.verticalCenter
                text: Translation.tr("Stop")
                Accessible.ignored: true
            }
        }
    }

    BarToolTip {
        extraVisibleCondition: root.shouldShowTooltip
        text: `${Privacy.recordingDescription}\n${Translation.tr("Click to stop")}`
    }
}
