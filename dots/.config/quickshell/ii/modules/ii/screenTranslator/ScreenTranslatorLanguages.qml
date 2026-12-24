pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.services

/** The languages the screen can be read in; those that are not installed say what they take up. */
Rectangle {
    id: root

    required property var languages
    required property string current
    required property var nameOf

    signal chosen(string code)
    signal closed()

    readonly property var entries: {
        const sorted = root.languages.slice().sort((a, b) => b.installed - a.installed || root.nameOf(a.code).localeCompare(root.nameOf(b.code)));
        return [{ code: "auto", installed: true, megabytes: 0 }, ...sorted];
    }

    function open() {
        root.visible = true;
        list.currentIndex = Math.max(0, root.entries.findIndex(e => e.code === root.current));
        list.positionViewAtIndex(list.currentIndex, ListView.Contain);
        list.forceActiveFocus();
    }
    function close() {
        if (!root.visible) return;
        root.visible = false;
        root.closed();
    }

    visible: false
    implicitWidth: 320
    implicitHeight: 440
    radius: Appearance.rounding.normal
    color: Appearance.m3colors.m3surfaceContainerHigh

    StyledRectangularShadow {
        target: root
        z: -1
    }

    StyledListView {
        id: list
        anchors.fill: parent
        anchors.margins: 8
        clip: true
        spacing: 2
        animateAppearance: false
        model: root.entries
        keyNavigationEnabled: true
        Accessible.role: Accessible.List
        Accessible.name: Translation.tr("Language of the screen")
        Keys.onReturnPressed: root.chosen(root.entries[list.currentIndex].code)
        Keys.onEnterPressed: root.chosen(root.entries[list.currentIndex].code)
        Keys.onSpacePressed: root.chosen(root.entries[list.currentIndex].code)
        Keys.onEscapePressed: root.close()
        // By its first letter, as in any list
        Keys.onPressed: event => {
            const key = event.text.toLowerCase();
            if (!/^\p{L}$/u.test(key)) return;
            const n = root.entries.length;
            for (let i = 1; i <= n; i++) {
                const at = (list.currentIndex + i) % n;
                if (root.nameOf(root.entries[at].code).toLowerCase().startsWith(key)) {
                    list.currentIndex = at;
                    break;
                }
            }
            event.accepted = true;
        }
        onCurrentIndexChanged: if (list.activeFocus) list.Accessible.announce(root.nameOf(root.entries[list.currentIndex].code))

        delegate: RippleButton {
            id: entry
            required property int index
            required property var modelData
            readonly property bool active: entry.modelData.code === root.current
            width: list.width
            implicitHeight: 40
            focusPolicy: Qt.NoFocus
            buttonRadius: Appearance.rounding.small
            toggled: entry.active
            colBackground: list.currentIndex === entry.index && list.activeFocus ? Appearance.colors.colLayer3Hover : ColorUtils.transparentize(Appearance.colors.colLayer3)
            colBackgroundHover: Appearance.colors.colLayer3Hover
            colRipple: Appearance.colors.colLayer3Active
            colBackgroundToggled: Appearance.colors.colSecondaryContainer
            colBackgroundToggledHover: Appearance.colors.colSecondaryContainerHover
            Accessible.name: root.nameOf(entry.modelData.code)
            onClicked: root.chosen(entry.modelData.code)
            contentItem: RowLayout {
                anchors.fill: parent
                anchors.leftMargin: 12
                anchors.rightMargin: 12
                StyledText {
                    Layout.fillWidth: true
                    text: root.nameOf(entry.modelData.code)
                    elide: Text.ElideRight
                    color: entry.active ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnLayer3
                }
                StyledText {
                    visible: !entry.modelData.installed
                    text: Translation.tr("%1 MB").arg(entry.modelData.megabytes)
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    color: Appearance.colors.colSubtext
                }
                MaterialSymbol {
                    visible: !entry.modelData.installed
                    text: "download"
                    iconSize: Appearance.font.pixelSize.larger
                    color: Appearance.colors.colSubtext
                }
            }
        }
    }
}
