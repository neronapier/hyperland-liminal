pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** A month with its events marked. Starts the week on the day that the user has chosen. */
ColumnLayout {
    id: root
    property date selected: new Date()
    property int year: root.selected.getFullYear()
    property int month: root.selected.getMonth()
    property real cell: 40
    /** Width of each column, if there is room to spread. */
    property real column: root.cell
    readonly property date first: {
        const d = new Date(root.year, root.month, 1);
        d.setDate(1 - (d.getDay() - DateTime.firstDayOfWeek + 7) % 7);
        return d;
    }
    readonly property date last: new Date(root.first.getFullYear(), root.first.getMonth(), root.first.getDate() + 41)
    readonly property string today: CalendarEvents.iso(DateTime.clock.date)

    signal picked(date day)
    signal activated(date day)

    onFirstChanged: CalendarEvents.show(root.first, root.last)
    Component.onCompleted: CalendarEvents.show(root.first, root.last)

    function move(months: int) {
        const d = new Date(root.year, root.month + months, 1);
        root.year = d.getFullYear();
        root.month = d.getMonth();
    }
    // Whoever has not chosen another day stays on the current one, at midnight or with another time zone.
    property bool followsToday: true
    function followToday() {
        // Also at the start, while the first bindings that look at `selected` are being worked out
        if (!root.followsToday || CalendarEvents.iso(root.selected) === root.today) return;
        const seen = root.year === root.selected.getFullYear() && root.month === root.selected.getMonth();
        root.selected = new Date();
        if (!seen) return;
        root.year = root.selected.getFullYear();
        root.month = root.selected.getMonth();
    }
    onTodayChanged: root.followToday()
    Connections {
        target: DateTime
        function onChanged() {
            root.followToday();
        }
    }
    function pick(day: date) {
        root.selected = day;
        root.followsToday = CalendarEvents.iso(day) === root.today;
        root.year = day.getFullYear();
        root.month = day.getMonth();
        root.picked(day);
    }
    function shift(days: int) {
        const s = root.selected;
        root.pick(new Date(s.getFullYear(), s.getMonth(), s.getDate() + days));
    }

    readonly property bool mirrored: LayoutMirroring.enabled // In the windows with Hebrew, not in the panels
    spacing: 4

    RowLayout {
        Layout.fillWidth: true
        spacing: 2
        StyledText {
            Layout.fillWidth: true
            Layout.leftMargin: 10
            text: {
                const t = Qt.locale().toString(new Date(root.year, root.month, 1), "MMMM yyyy");
                return t.charAt(0).toUpperCase() + t.slice(1);
            }
            font.pixelSize: Appearance.font.pixelSize.normal
            font.weight: Font.DemiBold
            color: Appearance.colors.colOnLayer1
        }
        component Arrow: RippleButton {
            property string symbol
            implicitWidth: 34
            implicitHeight: 34
            buttonRadius: Appearance.rounding.full
            contentItem: MaterialSymbol {
                text: parent.symbol
                iconSize: 20
                horizontalAlignment: Text.AlignHCenter
                verticalAlignment: Text.AlignVCenter
                color: Appearance.colors.colOnLayer1
            }
        }
        Arrow {
            symbol: "today"
            visible: CalendarEvents.iso(root.selected) !== root.today || root.month !== DateTime.clock.date.getMonth()
            Accessible.name: Translation.tr("Today")
            onClicked: root.pick(new Date())
            StyledToolTip { text: Translation.tr("Today") }
        }
        Arrow {
            symbol: root.mirrored ? "chevron_right" : "chevron_left"
            Accessible.name: Translation.tr("Previous month")
            onClicked: root.move(-1)
        }
        Arrow {
            symbol: root.mirrored ? "chevron_left" : "chevron_right"
            Accessible.name: Translation.tr("Next month")
            onClicked: root.move(1)
        }
    }

    Grid {
        id: grid
        Layout.alignment: Qt.AlignHCenter
        columns: 7
        activeFocusOnTab: true
        Accessible.role: Accessible.Table
        Accessible.name: Translation.tr("Calendar")
        Keys.onPressed: event => {
            const days = { [Qt.Key_Left]: root.mirrored ? 1 : -1, [Qt.Key_Right]: root.mirrored ? -1 : 1, [Qt.Key_Up]: -7, [Qt.Key_Down]: 7 }[event.key];
            if (days) root.shift(days);
            else if (event.key === Qt.Key_PageUp) root.move(-1);
            else if (event.key === Qt.Key_PageDown) root.move(1);
            else if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) root.activated(root.selected);
            else return;
            event.accepted = true;
        }

        Repeater {
            model: 7
            StyledText {
                required property int index
                width: root.column
                height: 26
                horizontalAlignment: Text.AlignHCenter
                verticalAlignment: Text.AlignVCenter
                text: Qt.locale().dayName((DateTime.firstDayOfWeek + index) % 7, Locale.ShortFormat).replace(".", "").slice(0, 2)
                font.pixelSize: Appearance.font.pixelSize.smaller
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        Repeater {
            model: 42
            AbstractButton {
                id: day
                required property int index
                readonly property date date: new Date(root.first.getFullYear(), root.first.getMonth(), root.first.getDate() + index)
                readonly property string iso: CalendarEvents.iso(date)
                readonly property bool inMonth: date.getMonth() === root.month
                readonly property bool isToday: iso === root.today
                readonly property bool isSelected: iso === CalendarEvents.iso(root.selected)
                readonly property int count: CalendarEvents.on(date).length
                width: root.column
                height: root.cell - 2
                focusPolicy: Qt.NoFocus
                hoverEnabled: true
                Accessible.name: Qt.locale().toString(day.date, "d MMMM yyyy")
                onClicked: root.pick(day.date)
                onDoubleClicked: root.activated(day.date)
                HoverHandler { cursorShape: Qt.PointingHandCursor }

                background: Item {
                    Rectangle {
                        anchors.centerIn: parent
                        width: Math.min(parent.width, parent.height) - 2
                        height: width
                        radius: Appearance.rounding.full
                        color: day.isToday ? Appearance.colors.colPrimary
                            : day.isSelected ? Appearance.colors.colSecondaryContainer
                            : day.hovered ? Appearance.colors.colLayer3Hover : "transparent"
                        border.width: day.isSelected && (day.isToday || grid.activeFocus) ? 2 : 0
                        border.color: day.isToday ? Appearance.colors.colOnPrimaryContainer : Appearance.colors.colPrimary
                    }
                }
                contentItem: Item {
                    StyledText {
                        anchors.centerIn: parent
                        anchors.verticalCenterOffset: day.count > 0 ? -2 : 0
                        text: day.date.getDate()
                        font.features: ({ "tnum": 1 })
                        color: day.isToday ? Appearance.colors.colOnPrimary
                            : day.isSelected ? Appearance.colors.colOnSecondaryContainer
                            : day.inMonth ? Appearance.colors.colOnLayer1 : Appearance.colors.colOutline
                    }
                    Row {
                        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 5 }
                        spacing: 2
                        Repeater {
                            model: Math.min(3, day.count)
                            Rectangle {
                                width: 4
                                height: 4
                                radius: 2
                                color: day.isToday ? Appearance.colors.colOnPrimary : Appearance.colors.colPrimary
                            }
                        }
                    }
                }
            }
        }
    }
}
