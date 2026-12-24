pragma ComponentBehavior: Bound
import qs.modules.common
import qs.modules.common.widgets
import qs.services
import QtQuick
import QtQuick.Layouts
import Quickshell

/**
 * Who is using the microphone, the camera or the screen, and the recording in progress with its button to stop it.
 */
GridLayout {
    id: root
    property bool vertical: false
    property bool compact: root.vertical // Without words

    readonly property var icons: ({
            "microphone": "mic",
            "camera": "videocam",
            "screen": "screen_share"
        })
    readonly property real thickness: root.vertical ? Appearance.sizes.baseVerticalBarWidth - 12 : 26

    columns: root.vertical ? 1 : -1
    columnSpacing: 0
    rowSpacing: 0

    Revealer {
        vertical: root.vertical
        reveal: Privacy.recording !== null
        Layout.alignment: Qt.AlignCenter

        RippleButton {
            id: stopButton
            // In what is left of the bar, to be as easy to reach as the rest
            implicitWidth: root.vertical ? root.thickness : recordingContent.implicitWidth + 20
            implicitHeight: root.vertical ? recordingContent.implicitHeight + 16 : root.thickness
            buttonRadius: Appearance.rounding.full
            colBackground: Appearance.colors.colErrorContainer
            colBackgroundHover: Appearance.colors.colErrorContainerHover
            colRipple: Appearance.colors.colErrorContainerActive
            Accessible.name: Translation.tr("Stop recording")
            Accessible.description: Privacy.recordingDescription
            onClicked: Privacy.stopRecording()

            contentItem: Item {
                GridLayout {
                    id: recordingContent
                    anchors.centerIn: parent
                    columns: root.vertical ? 1 : -1
                    columnSpacing: 6
                    rowSpacing: 4

                    MaterialSymbol {
                        Layout.alignment: Qt.AlignCenter
                        text: "stop_circle"
                        fill: 1
                        iconSize: Appearance.font.pixelSize.larger
                        color: Appearance.colors.colOnErrorContainer
                    }
                    StyledText {
                        Layout.alignment: Qt.AlignCenter
                        // The rest does not move with each second
                        Layout.preferredWidth: root.vertical ? implicitWidth : timeSize.advanceWidth
                        horizontalAlignment: Text.AlignHCenter
                        text: Privacy.time
                        color: Appearance.colors.colOnErrorContainer
                        font: timeSize.font
                        Accessible.ignored: true
                    }
                    TextMetrics {
                        id: timeSize
                        text: Privacy.time.replace(/\d/g, "0")
                        font {
                            family: Appearance.font.family.numbers
                            variableAxes: Appearance.font.variableAxes.numbers
                            pixelSize: root.vertical ? Appearance.font.pixelSize.smaller : Appearance.font.pixelSize.small
                            features: ({ "tnum": 1 })
                        }
                    }
                    MaterialSymbol {
                        Layout.alignment: Qt.AlignCenter
                        visible: Privacy.recording?.mic ?? false
                        text: "mic"
                        fill: 1
                        iconSize: Appearance.font.pixelSize.large
                        color: Appearance.colors.colOnErrorContainer
                    }
                    StyledText {
                        Layout.alignment: Qt.AlignCenter
                        visible: !root.compact
                        text: Translation.tr("Stop")
                        color: Appearance.colors.colOnErrorContainer
                        font.pixelSize: Appearance.font.pixelSize.small
                        font.weight: Font.DemiBold
                        Accessible.ignored: true
                    }
                }
            }

            PopupToolTip {
                text: `${Privacy.recordingDescription}\n${Translation.tr("Click to stop")}`
                anchorEdges: Config.options.bar.vertical ? (Config.options.bar.bottom ? Edges.Left : Edges.Right) : (Config.options.bar.bottom ? Edges.Top : Edges.Bottom)
            }
        }
    }

    Revealer {
        vertical: root.vertical
        reveal: Privacy.programs.length > 0
        Layout.alignment: Qt.AlignCenter
        Layout.leftMargin: !root.vertical && Privacy.recording !== null && reveal ? 4 : 0
        Layout.topMargin: root.vertical && Privacy.recording !== null && reveal ? 4 : 0

        MouseArea {
            id: usesArea
            // While it closes it still shows what it had
            property var programs: []
            property var uses: []
            readonly property bool some: Privacy.programs.length > 0
            Binding on programs {
                when: usesArea.some
                value: Privacy.programs
                restoreMode: Binding.RestoreNone
            }
            Binding on uses {
                when: usesArea.some
                value: Privacy.uses
                restoreMode: Binding.RestoreNone
            }

            implicitWidth: root.vertical ? root.thickness : usesContent.implicitWidth + 20
            implicitHeight: root.vertical ? usesContent.implicitHeight + 16 : root.thickness
            hoverEnabled: true
            acceptedButtons: Qt.NoButton
            Accessible.role: Accessible.StaticText
            Accessible.name: Privacy.description

            Rectangle {
                anchors.fill: parent
                radius: Appearance.rounding.full
                color: Appearance.colors.colPrimary
            }

            GridLayout {
                id: usesContent
                anchors.centerIn: parent
                columns: root.vertical ? 1 : -1
                columnSpacing: 5
                rowSpacing: 6

                Repeater {
                    model: usesArea.uses
                    MaterialSymbol {
                        required property string modelData
                        Layout.alignment: Qt.AlignCenter
                        text: root.icons[modelData]
                        fill: 1
                        iconSize: Appearance.font.pixelSize.larger
                        color: Appearance.colors.colOnPrimary
                    }
                }
                StyledText {
                    Layout.alignment: Qt.AlignCenter
                    Layout.maximumWidth: 110
                    visible: !root.compact
                    elide: Text.ElideRight
                    text: usesArea.programs.length > 1 ? String(usesArea.programs.length) : (usesArea.programs[0]?.name ?? "")
                    color: Appearance.colors.colOnPrimary
                    font.pixelSize: Appearance.font.pixelSize.small
                    font.weight: Font.DemiBold
                    Accessible.ignored: true
                }
            }

            StyledPopup {
                hoverTarget: usesArea

                ColumnLayout {
                    anchors.centerIn: parent
                    spacing: 6

                    StyledPopupHeaderRow {
                        icon: "privacy_tip"
                        label: Translation.tr("In use now")
                    }
                    Repeater {
                        model: usesArea.programs
                        RowLayout {
                            id: program
                            required property var modelData
                            Layout.fillWidth: true
                            spacing: 6

                            StyledText {
                                Layout.fillWidth: true
                                Layout.rightMargin: 12
                                Layout.maximumWidth: 260
                                elide: Text.ElideRight
                                text: program.modelData.name
                                color: Appearance.colors.colOnSurfaceVariant
                            }
                            Repeater {
                                model: program.modelData.uses
                                MaterialSymbol {
                                    required property string modelData
                                    text: root.icons[modelData]
                                    fill: 1
                                    iconSize: Appearance.font.pixelSize.large
                                    color: Appearance.colors.colPrimary
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
