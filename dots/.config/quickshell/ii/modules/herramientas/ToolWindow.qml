import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.modules.archivos
import qs.services

/** Window of a small program: its title, its own buttons and the one that closes it. */
ApplicationWindow {
    id: root
    LayoutMirroring.enabled: Translation.rightToLeft
    LayoutMirroring.childrenInherit: true
    property var place: ({})
    property string heading: root.title
    property string subheading
    property bool barShown: true
    property real toastMargin: 24
    default property alias content: body.data
    property alias actions: actionRow.data
    property alias leading: leadingRow.data
    readonly property alias toast: toastItem
    /** Space and Enter belong to the button reached with Tab, before any shortcut of the window. */
    readonly property bool onButton: root.activeFocusItem?.visualFocus ?? false

    signal finished()

    visible: true
    color: Appearance.m3colors.m3background
    onClosing: event => {
        event.accepted = root.leave();
        if (event.accepted) root.finished();
    }
    /** To keep the window open if there is something that would be lost. */
    function leave(): bool {
        return true;
    }

    /** First letter in capitals and a full stop: errors come from the console. */
    function sentence(text: string): string {
        return text.charAt(0).toUpperCase() + text.slice(1) + (/[.!?]$/.test(text) ? "" : ".");
    }

    Item {
        id: bar
        visible: root.barShown
        anchors { left: parent.left; right: parent.right; top: parent.top }
        height: visible ? 52 : 0
        RowLayout {
            anchors { fill: parent; leftMargin: 18; rightMargin: 8 }
            spacing: 4
            RowLayout {
                id: leadingRow
                Layout.fillWidth: false
                spacing: 4
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 0
                StyledText {
                    Layout.fillWidth: true
                    text: root.heading
                    textFormat: Text.PlainText
                    elide: Text.ElideMiddle
                    font.family: Appearance.font.family.title
                    font.pixelSize: Appearance.font.pixelSize.large
                    font.variableAxes: Appearance.font.variableAxes.title
                    color: Appearance.colors.colOnLayer0
                    Accessible.role: Accessible.Heading
                    Accessible.name: text
                }
                StyledText {
                    Layout.fillWidth: true
                    visible: text.length > 0
                    text: root.subheading
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    color: Appearance.colors.colOnSurfaceVariant
                }
            }
            RowLayout {
                id: actionRow
                Layout.fillWidth: false
                spacing: 2
            }
            SettingButton {
                symbol: "close"
                tip: Translation.tr("Close")
                onClicked: root.close()
            }
        }
    }
    Item {
        id: body
        anchors { left: parent.left; right: parent.right; top: bar.bottom; bottom: parent.bottom }
    }
    FilesToast {
        id: toastItem
        z: 50
        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: root.toastMargin }
    }
}
