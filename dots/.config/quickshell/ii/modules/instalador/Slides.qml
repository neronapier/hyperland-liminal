pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import Quickshell.Widgets
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/** What can be done with Umbra, while the system is copied. */
Rectangle {
    id: root
    property bool playing: true
    property int current: 0
    readonly property var slides: [
        { image: "escritorio", title: Translation.tr("This is Umbra"), text: Translation.tr("The desktop takes its colors from the wallpaper. Change it with Ctrl + Super + T and everything changes with it.") },
        { image: "buscar", title: Translation.tr("Press Super and type"), text: Translation.tr("Open programs, find files, do sums or look something up, without leaving the keyboard.") },
        { image: "lateral", title: Translation.tr("What you need, on one side"), text: Translation.tr("Super + N opens the settings you use every day: network, sound, Bluetooth, notifications and calendar.") },
        { image: "archivos", title: Translation.tr("Your files, in order"), text: Translation.tr("Super + E opens Files, with tabs, previews and your drives always at hand.") },
        { image: "ajustes", title: Translation.tr("Every setting in one window"), text: Translation.tr("Super + I opens the settings: network, displays, users, language and the look of the desktop. Type what you need and it finds it.") },
        { image: "espacios", title: Translation.tr("Room for everything"), text: Translation.tr("Super + Tab shows your workspaces and their windows. With Super and a number you go straight to one.") }
    ]

    function go(i) {
        root.current = (i + root.slides.length) % root.slides.length;
        timer.restart();
    }

    radius: Appearance.rounding.normal
    color: Appearance.colors.colLayer1
    clip: true

    Timer {
        id: timer
        interval: 12000
        repeat: true
        running: root.playing
        onTriggered: root.go(root.current + 1)
    }

    RowLayout {
        anchors.fill: parent
        anchors.margins: 24
        spacing: 28

        ClippingRectangle {
            Layout.alignment: Qt.AlignVCenter
            Layout.preferredWidth: root.width * 0.62
            Layout.preferredHeight: width * 9 / 16
            radius: Appearance.rounding.normal
            color: "transparent"
            Repeater {
                model: root.slides
                StyledImage {
                    required property var modelData
                    required property int index
                    anchors.fill: parent
                    source: Quickshell.shellPath(`modules/instalador/slides/${modelData.image}-${Setup.lang}.webp`)
                    fillMode: Image.PreserveAspectFit
                    opacity: index === root.current ? 1 : 0
                    Behavior on opacity {
                        NumberAnimation { duration: 400; easing.type: Easing.InOutQuad }
                    }
                }
            }
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 10
            Item { Layout.fillHeight: true }
            StyledText {
                Layout.fillWidth: true
                text: root.slides[root.current].title
                color: Appearance.colors.colOnSurface
                wrapMode: Text.Wrap
                font {
                    family: Appearance.font.family.title
                    pixelSize: 26
                    variableAxes: Appearance.font.variableAxes.title
                }
            }
            StyledText {
                Layout.fillWidth: true
                text: root.slides[root.current].text
                color: Appearance.colors.colOnSurfaceVariant
                wrapMode: Text.Wrap
                lineHeight: 1.15
            }
            Item { Layout.fillHeight: true }
            RowLayout {
                spacing: 8
                ActionButton {
                    implicitWidth: 38
                    symbol: "chevron_left"
                    Accessible.name: Translation.tr("Previous")
                    onClicked: root.go(root.current - 1)
                }
                Repeater {
                    model: root.slides.length
                    Rectangle {
                        required property int index
                        implicitWidth: index === root.current ? 22 : 8
                        implicitHeight: 8
                        radius: 4
                        color: index === root.current ? Appearance.colors.colPrimary : Appearance.colors.colOutline
                    }
                }
                ActionButton {
                    implicitWidth: 38
                    symbol: "chevron_right"
                    Accessible.name: Translation.tr("Next")
                    onClicked: root.go(root.current + 1)
                }
            }
        }
    }
}
