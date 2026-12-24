pragma ComponentBehavior: Bound
import QtQuick
import qs.services
import qs.modules.common
import qs.modules.waffle.looks

/**
 * Who is using the microphone, the camera or the screen.
 */
BarButton {
    id: root

    readonly property var icons: ({
            "microphone": "mic",
            "camera": "video",
            "screen": "desktop"
        })

    visible: Privacy.programs.length > 0
    Accessible.role: Accessible.StaticText
    Accessible.name: Privacy.description

    contentItem: Item {
        implicitWidth: content.implicitWidth
        implicitHeight: content.implicitHeight
        Row {
            id: content
            anchors.centerIn: parent
            spacing: 6
            Repeater {
                model: Privacy.uses
                FluentIcon {
                    required property string modelData
                    icon: root.icons[modelData]
                    filled: true
                    implicitSize: 18
                    color: Looks.colors.accent
                }
            }
        }
    }

    BarToolTip {
        extraVisibleCondition: root.shouldShowTooltip
        text: Privacy.description
    }
}
