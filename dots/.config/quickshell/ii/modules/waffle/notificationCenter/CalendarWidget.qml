pragma ComponentBehavior: Bound
import QtQml
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import qs.modules.waffle.looks

BodyRectangle {
    id: root

    // State
    property bool collapsed

    // Locale
    property var locale: Config.options.calendar.locale ? Qt.locale(Config.options.calendar.locale) : Translation.locale
    readonly property int firstDayOfWeek: Config.options.calendar.locale ? root.locale.firstDayOfWeek : DateTime.firstDayOfWeek

    implicitHeight: collapsed ? 0 : contentColumn.implicitHeight
    implicitWidth: contentColumn.implicitWidth

    Behavior on implicitHeight {
        animation: Looks.transition.enter.createObject(this)
    }

    clip: true
    ColumnLayout {
        id: contentColumn
        spacing: 12
        CalendarHeader {
            Layout.topMargin: 10
            Layout.fillWidth: true
        }
        ColumnLayout {
            Layout.fillWidth: true
            Layout.leftMargin: 5
            Layout.rightMargin: 5
            spacing: 1
            Row { // Not a DayOfWeekRow, which only knows the first day of its language
                Layout.fillWidth: true
                spacing: calendarView.buttonSpacing
                Repeater {
                    model: 7
                    Item {
                        id: dayOfWeekItem
                        required property int index
                        implicitHeight: calendarView.buttonSize
                        implicitWidth: calendarView.buttonSize
                        WText {
                            anchors.centerIn: parent
                            text: {
                                const name = root.locale.standaloneDayName((root.firstDayOfWeek + dayOfWeekItem.index) % 7, Locale.ShortFormat);
                                const result = name.split(" ").pop(); // In some languages it begins with «day»
                                return Config.options.waffles.calendar.force2CharDayOfWeek ? result.substring(0, 2) : result;
                            }
                            color: Looks.colors.fg
                            font.pixelSize: Looks.font.pixelSize.large
                        }
                    }
                }
            }
            CalendarView {
                id: calendarView
                firstDayOfWeek: root.firstDayOfWeek
                verticalPadding: 2
                buttonSize: 41 // ???
                buttonSpacing: 6
                buttonVerticalSpacing: 1
                Layout.fillWidth: true
                delegate: DayButton {}
            }
        }
    }

    component DayButton: WButton {
        id: dayButton
        Accessible.name: Translation.locale.toString(dayButton.model.date, "d MMMM yyyy")
        required property var model
        checked: model.today
        enabled: hovered || checked || model.month === calendarView.focusedMonth
        implicitWidth: calendarView.buttonSize
        implicitHeight: calendarView.buttonSize
        radius: height / 2
        focusPolicy: Qt.NoFocus // It does nothing yet

        required property int index

        contentItem: Item {
            WText {
                anchors.centerIn: parent
                text: dayButton.model.day
                color: dayButton.fgColor
                font.pixelSize: Looks.font.pixelSize.larger
            }
        }
    }

    component CalendarHeader: RowLayout {
        Layout.leftMargin: 8
        Layout.rightMargin: 8
        spacing: 8

        WBorderlessButton {
            Layout.fillWidth: true
            implicitHeight: 34
            Accessible.name: Translation.locale.toString(calendarView.focusedDate, "MMMM yyyy")
            contentItem: Item {
                WText {
                    anchors.fill: parent
                    horizontalAlignment: Text.AlignLeft
                    text: Translation.locale.toString(calendarView.focusedDate, "MMMM yyyy")
                    font.pixelSize: Looks.font.pixelSize.large
                    font.weight: Looks.font.weight.strong
                }
            }
        }
        ScrollMonthButton {
            scrollDown: false
        }
        ScrollMonthButton {
            scrollDown: true
        }
    }

    component ScrollMonthButton: WBorderlessButton {
        id: scrollMonthButton
        Accessible.name: scrollMonthButton.scrollDown ? Translation.tr("Next month") : Translation.tr("Previous month")
        required property bool scrollDown
        Layout.alignment: Qt.AlignVCenter

        onClicked: {
            calendarView.scrollMonthsAndSnap(scrollDown ? 1 : -1);
        }
        implicitWidth: 32
        implicitHeight: 34

        contentItem: FluentIcon {
            filled: true
            implicitSize: 12
            icon: scrollMonthButton.scrollDown ? "caret-down" : "caret-up"
        }
    }
}
