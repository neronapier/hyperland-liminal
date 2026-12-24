import QtQuick
import QtQuick.Layouts
import qs
import qs.services
import qs.modules.common
import qs.modules.waffle.looks

BarButton {
    id: root

    leftInset: root.mirrored ? 12 : 0
    rightInset: root.mirrored ? 0 : 12 // For now this is the rightmost button. Desktop peek is useless. (for now)
    leftPadding: root.mirrored ? 22 : 12
    rightPadding: root.mirrored ? 12 : 22

    checked: GlobalStates.sidebarRightOpen
    onClicked: {
        GlobalStates.sidebarRightOpen = !GlobalStates.sidebarRightOpen;
    }

    contentItem: Item {
        // anchors.centerIn: parent
        implicitHeight: contentLayout.implicitHeight
        implicitWidth: contentLayout.implicitWidth
        Row {
            id: contentLayout
            anchors.centerIn: parent
            spacing: 7
            
            Column {
                anchors.verticalCenter: parent.verticalCenter
                WText {
                    anchors.right: parent.right
                    text: DateTime.time
                }
                WText {
                    anchors.right: parent.right
                    text: DateTime.date
                }
            }
            FluentIcon {
                visible: Notifications.silent
                anchors.verticalCenter: parent.verticalCenter
                icon: "alert-snooze"
                implicitSize: 18
                filled: true
            }
        }
    }

    BarToolTip {
        id: tooltip
        extraVisibleCondition: root.shouldShowTooltip
        text: `${Translation.locale.toString(DateTime.clock.date, "dddd, " + Translation.tr("MMMM d, yyyy"))}\n\n${Translation.locale.toString(DateTime.clock.date, "ddd " + DateTime.shortTimeFormat)}`
    }
}
