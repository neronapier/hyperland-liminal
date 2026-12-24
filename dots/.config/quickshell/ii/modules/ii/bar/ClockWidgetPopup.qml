import qs.modules.common
import qs.modules.common.widgets
import qs.services
import QtQuick
import QtQuick.Layouts

StyledPopup {
    id: root
    property string formattedDate: DateTime.clock.date.toLocaleDateString(Translation.locale, Locale.LongFormat)
    property string formattedTime: DateTime.time
    property string formattedUptime: DateTime.uptime
    property string todosSection: getUpcomingTodos()

    function getUpcomingTodos() {
        const unfinishedTodos = Todo.list.filter(function (item) {
            return !item.done;
        });
        if (unfinishedTodos.length === 0) {
            return Translation.tr("No pending tasks");
        }

        // Limit to first 5 todos to keep popup manageable
        const limitedTodos = unfinishedTodos.slice(0, 5);
        let todoText = limitedTodos.map(function (item, index) {
            return `  ${index + 1}. ${item.content}`;
        }).join('\n');

        if (unfinishedTodos.length > 5) {
            todoText += `\n  ${Translation.tr("... and %1 more").arg(unfinishedTodos.length - 5)}`;
        }

        return todoText;
    }

    ColumnLayout {
        id: columnLayout
        anchors.centerIn: parent
        spacing: 4

        StyledPopupHeaderRow {
            icon: "calendar_month"
            label: root.formattedDate
        }

        StyledPopupValueRow {
            icon: "timelapse"
            label: Translation.tr("System uptime:")
            value: root.formattedUptime
        }

        Repeater {
            model: CalendarEvents.upcoming
            StyledPopupValueRow {
                required property var modelData
                icon: "event"
                label: modelData.title.length > 32 ? modelData.title.slice(0, 31) + "…" : modelData.title
                value: {
                    const day = modelData.firstDay === CalendarEvents.today ? "" : Translation.locale.toString(new Date(`${modelData.firstDay}T12:00`), "ddd d ");
                    return day + CalendarEvents.timeText(modelData);
                }
            }
        }

        StyledPopupValueRow {
            visible: Alarms.next !== null
            icon: "alarm"
            label: Translation.tr("Alarm")
            value: Alarms.next ? Translation.locale.toString(new Date(Alarms.next.next * 1000), `ddd ${DateTime.shortTimeFormat}`) : ""
        }

        // Tasks
        Column {
            spacing: 0
            Layout.fillWidth: true

            StyledPopupValueRow {
                anchors.left: parent.left
                icon: "checklist"
                label: Translation.tr("To Do:")
                value: ""
            }

            StyledText {
                anchors.left: parent.left
                horizontalAlignment: Text.AlignLeft
                wrapMode: Text.Wrap
                color: Appearance.colors.colOnSurfaceVariant
                text: root.todosSection
            }
        }
    }
}
