import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** The days on which something repeats: 1 is Monday and 7, Sunday. */
RowLayout {
    id: root
    property var days: []
    spacing: 6
    Repeater {
        model: 7
        AbstractButton {
            id: button
            required property int index
            readonly property int day: (DateTime.firstDayOfWeek + index + 6) % 7 + 1
            readonly property string name: Translation.locale.dayName(day % 7)
            implicitWidth: 40
            implicitHeight: 40
            checkable: false
            checked: root.days.includes(day)
            activeFocusOnTab: true
            hoverEnabled: true
            Accessible.role: Accessible.CheckBox
            Accessible.name: name
            onClicked: root.days = checked ? root.days.filter(d => d !== day) : [...root.days, day].sort()
            HoverHandler { cursorShape: Qt.PointingHandCursor }
            background: Rectangle {
                radius: Appearance.rounding.full
                color: button.checked ? Appearance.colors.colPrimary : button.hovered ? Appearance.colors.colLayer3Hover : Appearance.colors.colSurfaceContainerLow
                FocusRing { target: button; radius: height / 2 }
            }
            contentItem: StyledText {
                horizontalAlignment: Text.AlignHCenter
                verticalAlignment: Text.AlignVCenter
                text: Translation.locale.dayName(button.day % 7, Locale.ShortFormat).charAt(0).toUpperCase() + Translation.locale.dayName(button.day % 7, Locale.ShortFormat).charAt(1)
                color: button.checked ? Appearance.colors.colOnPrimary : Appearance.colors.colOnSurface
            }
            StyledToolTip { text: button.name }
        }
    }
}
