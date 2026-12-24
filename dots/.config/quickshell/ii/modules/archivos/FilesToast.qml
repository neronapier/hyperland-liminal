import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * Says what has just happened, with the possibility of undoing it.
 */
Rectangle {
    id: root
    property string text: ""
    property bool failed: false
    property string action: ""
    property var run: null
    property bool shown: false

    function show(text, failed, action, run) {
        root.text = text;
        root.failed = failed ?? false;
        root.action = action ?? "";
        root.run = run ?? null;
        root.shown = true;
        hide.interval = failed ? 9000 : 5000;
        hide.restart();
        root.Accessible.announce(text, failed ? Accessible.Assertive : Accessible.Polite);
    }

    Timer {
        id: hide
        running: root.shown && !hover.hovered
        onTriggered: root.shown = false
    }
    HoverHandler { id: hover }

    width: Math.min(row.implicitWidth + 28, (parent?.width ?? 400) - 32)
    height: Math.max(48, label.implicitHeight + 24)
    radius: Appearance.rounding.normal
    color: failed ? Appearance.colors.colErrorContainer : Appearance.m3colors.m3inverseSurface
    readonly property color ink: failed ? Appearance.colors.colOnErrorContainer : Appearance.m3colors.m3inverseOnSurface
    opacity: shown ? 1 : 0
    visible: opacity > 0
    transform: Translate {
        y: root.shown ? 0 : 12
        Behavior on y {
            NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
        }
    }
    Behavior on opacity {
        NumberAnimation { duration: 150; easing.type: Easing.OutCubic }
    }
    Accessible.role: Accessible.AlertMessage
    Accessible.name: text

    RowLayout {
        id: row
        anchors.fill: parent
        anchors.leftMargin: 18
        anchors.rightMargin: 8
        spacing: 12
        StyledText {
            id: label
            Layout.fillWidth: true
            Layout.maximumWidth: implicitWidth + 1
            text: root.text
            textFormat: Text.PlainText
            wrapMode: Text.WrapAtWordBoundaryOrAnywhere
            maximumLineCount: 4
            elide: Text.ElideRight
            font.family: Appearance.font.family.main
            color: root.ink
        }
        RippleButton {
            visible: root.action !== ""
            implicitHeight: 32
            horizontalPadding: 14
            buttonRadius: Appearance.rounding.full
            focusPolicy: Qt.TabFocus
            colBackgroundHover: Qt.rgba(root.ink.r, root.ink.g, root.ink.b, 0.14)
            colRipple: Qt.rgba(root.ink.r, root.ink.g, root.ink.b, 0.2)
            onClicked: {
                root.shown = false;
                root.run?.();
            }
            contentItem: StyledText {
                text: root.action
                font.weight: Font.DemiBold
                color: root.failed ? root.ink : Appearance.m3colors.m3inversePrimary
            }
        }
        FilesButton {
            visible: root.action === ""
            implicitWidth: 32
            implicitHeight: 32
            symbol: "close"
            iconSize: 18
            tip: ""
            focusPolicy: Qt.NoFocus
            colBackgroundHover: Qt.rgba(root.ink.r, root.ink.g, root.ink.b, 0.14)
            contentItem: Item {
                MaterialSymbol {
                    anchors.centerIn: parent
                    text: "close"
                    iconSize: 18
                    color: root.ink
                }
            }
            onClicked: root.shown = false
        }
    }
}
