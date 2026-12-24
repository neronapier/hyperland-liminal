import QtQuick
import QtQuick.Layouts
import QtQuick.Window
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** A page of the system: title, error of the last change and groups. */
StyledFlickable {
    id: root
    property string title
    property string error
    /** Commands whose last error is shown above. */
    property SystemCommand errorSource: null
    readonly property string shownError: root.error || (root.errorSource?.error ?? "")
    property bool loading: false
    /** What would be lost by leaving; empty if nothing. The window asks before, and calls `discard` if they go on. */
    property string losing: ""
    function discard() {}
    default property alias groups: column.data
    property alias titleActions: titleRow.data
    readonly property real side: 28

    signal errorClosed()

    clip: true
    contentHeight: column.implicitHeight + column.y + 40
    contentWidth: width

    /** Scrolls up to a group and points at it. What it shows may still be on its way, so for a moment it is followed. */
    function reveal(section: string) {
        root.wanted = section;
        root.pointed = false;
        following.restart();
        root.follow();
    }
    property string wanted
    property bool pointed: false
    function follow() {
        if (root.wanted.length === 0 || root.loading) return;
        const shown = Array.from(column.children).filter(g => g.visible && g.section !== undefined);
        const group = shown.find(g => g.section === root.wanted) ?? shown.find(g => (g.leadsTo ?? []).includes(root.wanted));
        if (!group) return;
        root.contentY = Math.max(0, Math.min(group.y + column.y - 20, root.contentHeight - root.height));
        if (!root.pointed) group.flash();
        root.pointed = true;
    }
    onContentHeightChanged: Qt.callLater(root.follow)
    onLoadingChanged: Qt.callLater(root.follow)
    onMovementStarted: root.wanted = ""
    Timer {
        id: following
        interval: 1500
        running: false
        onTriggered: root.wanted = ""
    }

    // What has the keyboard is always in sight.
    readonly property Item focused: Window.activeFocusItem
    onFocusedChanged: {
        for (let i = root.focused; i; i = i.parent) {
            if (i !== column) continue;
            const y = root.focused.mapToItem(root.contentItem, 0, 0).y;
            if (y < root.contentY + 12) root.contentY = Math.max(0, y - 24);
            else if (y + root.focused.height > root.contentY + root.height - 12)
                root.contentY = Math.min(root.contentHeight - root.height, y + root.focused.height - root.height + 24);
            return;
        }
    }

    ColumnLayout {
        id: column
        y: 24
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(root.width - root.side * 2, 720)
        spacing: 26
        opacity: root.loading ? 0 : 1
        Behavior on opacity {
            NumberAnimation { duration: 150; easing.type: Easing.OutCubic }
        }

        RowLayout {
            id: titleRow
            Layout.fillWidth: true
            spacing: 6
            StyledText {
                Layout.fillWidth: true
                text: root.title
                font.family: Appearance.font.family.title
                font.pixelSize: 26
                font.variableAxes: Appearance.font.variableAxes.title
                color: Appearance.colors.colOnLayer1
                elide: Text.ElideRight
                Accessible.role: Accessible.Heading
                Accessible.name: text
            }
        }
        SettingNotice {
            error: root.error.length > 0 || !(root.errorSource?.denied ?? false)
            icon: error ? "error" : "lock"
            text: root.shownError
            onVisibleChanged: if (visible) root.contentY = 0
            SettingButton {
                symbol: "close"
                tip: Translation.tr("Close")
                onClicked: {
                    if (root.errorSource) root.errorSource.error = "";
                    root.errorClosed();
                }
            }
        }
    }

    MaterialLoadingIndicator {
        parent: root
        anchors.centerIn: parent
        // Almost everything answers at once: it only shows if it takes long.
        visible: late.done && root.loading
        loading: visible
        Timer {
            id: late
            property bool done: false
            interval: 300
            running: root.loading
            onTriggered: done = true
        }
    }
}
