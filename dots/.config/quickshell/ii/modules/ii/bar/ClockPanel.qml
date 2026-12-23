pragma ComponentBehavior: Bound
import qs.modules.common
import qs.modules.common.widgets
import qs.services
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

/** Calendar, events, next alarm and world clocks. It opens with a click on the clock. */
LazyLoader {
    id: root
    required property Item anchorItem
    property bool open: false
    active: root.open

    // Anything outside closes it, so clicking on the clock again would open it once more.
    property real closedAt: 0
    function toggle() {
        if (root.open) root.close();
        else if (Date.now() - root.closedAt > 250) root.open = true;
    }
    function close() {
        root.open = false;
        root.closedAt = Date.now();
    }
    function settings(page: string) {
        root.close();
        Quickshell.execDetached(["liminal", "settings", page]);
    }

    component: PanelWindow {
        id: panel
        readonly property bool vertical: Config.options.bar.vertical
        readonly property bool end: Config.options.bar.bottom
        readonly property real gap: Appearance.sizes.elevationMargin
        screen: root.anchorItem.QsWindow.window?.screen
        color: "transparent"
        exclusionMode: ExclusionMode.Ignore
        WlrLayershell.namespace: "quickshell:popup"
        WlrLayershell.layer: WlrLayer.Overlay
        WlrLayershell.keyboardFocus: WlrKeyboardFocus.OnDemand
        implicitWidth: background.implicitWidth + gap * 2
        implicitHeight: background.implicitHeight + gap * 2
        anchors {
            left: !(vertical && end)
            right: vertical && end
            top: vertical || !end
            bottom: !vertical && end
        }
        readonly property point place: root.anchorItem.QsWindow.mapFromItem(root.anchorItem, root.anchorItem.width / 2, root.anchorItem.height / 2)
        margins {
            left: vertical ? Appearance.sizes.verticalBarWidth : Math.max(0, Math.min((screen?.width ?? 0) - implicitWidth, place.x - implicitWidth / 2))
            right: Appearance.sizes.verticalBarWidth
            top: vertical ? Math.max(0, Math.min((screen?.height ?? 0) - implicitHeight, place.y - implicitHeight / 2)) : Appearance.sizes.barHeight
            bottom: Appearance.sizes.barHeight
        }
        mask: Region { item: background }

        Component.onCompleted: {
            GlobalFocusGrab.addDismissable(panel);
            zoneList.running = Config.options.time.worldClocks.length > 0;
        }
        Component.onDestruction: GlobalFocusGrab.removeDismissable(panel)
        Connections {
            target: GlobalFocusGrab
            function onDismissed() {
                root.close();
            }
        }
        property var zones: []
        Process {
            id: zoneList
            command: ["liminal", "system", "time", "zones"]
            stdout: StdioCollector { onStreamFinished: panel.zones = JSON.parse(text) }
        }

        StyledRectangularShadow {
            target: background
            opacity: background.opacity
        }
        Rectangle {
            id: background
            anchors.centerIn: parent
            implicitWidth: column.implicitWidth + 28
            implicitHeight: column.implicitHeight + 28
            radius: Appearance.rounding.windowRounding
            color: Appearance.m3colors.m3surfaceContainer
            border.width: 1
            border.color: Appearance.colors.colLayer0Border
            focus: true
            Keys.onEscapePressed: root.close()

            transformOrigin: panel.vertical ? Item.Center : panel.end ? Item.Bottom : Item.Top
            opacity: 0
            scale: 0.97
            Component.onCompleted: {
                opacity = 1;
                scale = 1;
            }
            Behavior on opacity { NumberAnimation { duration: Appearance.timed(160); easing.type: Easing.OutCubic } }
            Behavior on scale { NumberAnimation { duration: Appearance.timed(160); easing.type: Easing.OutCubic } }

            component Line: RowLayout {
                id: line
                property string icon
                property string text
                property string value
                Layout.fillWidth: true
                spacing: 8
                MaterialSymbol {
                    text: line.icon
                    iconSize: Appearance.font.pixelSize.larger
                    color: Appearance.colors.colOnSurfaceVariant
                }
                StyledText {
                    Layout.fillWidth: true
                    Layout.maximumWidth: 200
                    text: line.text
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    color: Appearance.colors.colOnSurface
                }
                StyledText {
                    text: line.value
                    font.features: ({ "tnum": 1 })
                    color: Appearance.colors.colOnSurfaceVariant
                }
            }
            component Heading: StyledText {
                Layout.fillWidth: true
                Layout.topMargin: 6
                font.pixelSize: Appearance.font.pixelSize.smallie
                font.weight: Font.DemiBold
                color: Appearance.colors.colOnSurfaceVariant
                elide: Text.ElideRight
            }

            ColumnLayout {
                id: column
                anchors.centerIn: parent
                spacing: 8
                MonthGrid {
                    id: month
                    onActivated: root.settings("calendar")
                }
                Heading {
                    Layout.maximumWidth: month.implicitWidth
                    text: {
                        const t = month.selected.toLocaleDateString(Qt.locale(), Locale.LongFormat);
                        return t.charAt(0).toUpperCase() + t.slice(1);
                    }
                }
                Repeater {
                    id: events
                    model: CalendarEvents.on(month.selected).slice(0, 4)
                    Line {
                        required property var modelData
                        icon: "event"
                        text: modelData.title
                        value: CalendarEvents.timeText(modelData)
                    }
                }
                StyledText {
                    visible: events.count === 0
                    text: Translation.tr("Nothing planned")
                    color: Appearance.colors.colOnSurfaceVariant
                }
                Heading {
                    visible: clocks.count > 0
                    text: Translation.tr("World clocks")
                }
                Repeater {
                    id: clocks
                    model: Config.options.time.worldClocks
                    Line {
                        required property string modelData
                        readonly property var zone: panel.zones.find(z => z.zone === modelData)
                        icon: "public"
                        text: zone?.city ?? modelData.split("/").pop().replace(/_/g, " ")
                        value: {
                            const now = DateTime.clock.date;
                            const there = zone?.offset;
                            return there === undefined ? "" : Qt.locale().toString(new Date(now.getTime() + (there + now.getTimezoneOffset()) * 60000), DateTime.shortTimeFormat);
                        }
                    }
                }
                Line {
                    visible: Alarms.next !== null
                    Layout.topMargin: 6
                    icon: "alarm"
                    text: Alarms.next ? Alarms.next.label || Translation.tr("Alarm") : ""
                    value: Alarms.next ? Qt.locale().toString(new Date(Alarms.next.next * 1000), `ddd ${DateTime.shortTimeFormat}`) : ""
                }
                RowLayout {
                    Layout.fillWidth: true
                    Layout.topMargin: 4
                    spacing: 6
                    component Action: RippleButton {
                        id: action
                        property string symbol
                        property string label
                        Layout.fillWidth: true
                        implicitHeight: 36
                        buttonRadius: Appearance.rounding.full
                        activeFocusOnTab: true
                        colBackground: Appearance.colors.colSecondaryContainer
                        colBackgroundHover: Appearance.colors.colSecondaryContainerHover
                        colRipple: Appearance.colors.colSecondaryContainerActive
                        Accessible.name: label
                        Keys.onReturnPressed: click()
                        contentItem: Item {
                            implicitWidth: actionRow.implicitWidth + 24
                            RowLayout {
                                id: actionRow
                                anchors.centerIn: parent
                                spacing: 6
                                MaterialSymbol {
                                    text: action.symbol
                                    iconSize: Appearance.font.pixelSize.larger
                                    color: Appearance.colors.colOnSecondaryContainer
                                }
                                StyledText {
                                    text: action.label
                                    color: Appearance.colors.colOnSecondaryContainer
                                }
                            }
                        }
                        Rectangle {
                            anchors.fill: parent
                            visible: action.visualFocus
                            radius: height / 2
                            color: "transparent"
                            border.width: 2
                            border.color: Appearance.colors.colPrimary
                        }
                    }
                    Action {
                        symbol: "calendar_month"
                        label: Translation.tr("Calendar")
                        onClicked: root.settings("calendar")
                    }
                    Action {
                        symbol: "alarm"
                        label: Translation.tr("Alarms")
                        onClicked: root.settings("alarms")
                    }
                }
            }
        }
    }
}
