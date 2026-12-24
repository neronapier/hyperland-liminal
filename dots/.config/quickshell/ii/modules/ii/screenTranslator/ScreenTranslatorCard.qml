pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

/** What has to be decided or known before going on, in the middle of the screen. */
Rectangle {
    id: root

    property string icon
    property string title
    property string text
    property bool failed: false
    /** Of a list of `{ icon, title, text }`. */
    property var facts: []
    /** From 0 to 1; below, nothing is being done. */
    property real progress: -1
    property string status
    property string accept
    property string cancel
    property string other

    signal accepted()
    signal cancelled()
    signal othered()

    implicitHeight: content.implicitHeight + 48
    radius: Appearance.rounding.large
    color: Appearance.m3colors.m3surfaceContainerHigh
    Accessible.role: Accessible.Dialog
    Accessible.name: root.title
    Accessible.description: [root.text, ...root.facts.map(f => `${f.title}. ${f.text}`)].filter(t => t).join(" ")

    /** Enter accepts from the beginning. Not what sends something out: it may have been pressed for what was there before. */
    property bool careful: false
    onIconChanged: if (root.icon) Qt.callLater(() => (acceptButton.visible && !root.careful ? acceptButton : cancelButton).forceActiveFocus())
    Keys.onEscapePressed: if (cancelButton.visible) root.cancelled()
    FocusTrap {
        target: root
        active: root.visible
    }

    ColumnLayout {
        id: content
        anchors {
            left: parent.left
            right: parent.right
            top: parent.top
            margins: 24
        }
        spacing: 16

        RowLayout {
            Layout.fillWidth: true
            spacing: 12
            MaterialSymbol {
                text: root.icon
                iconSize: 28
                color: Appearance.colors.colPrimary
            }
            StyledText {
                Layout.fillWidth: true
                text: root.title
                wrapMode: Text.Wrap
                font.pixelSize: Appearance.font.pixelSize.huge
                font.family: Appearance.font.family.title
                color: Appearance.m3colors.m3onSurface
            }
        }

        StyledText {
            Layout.fillWidth: true
            visible: text !== ""
            text: root.text
            wrapMode: Text.Wrap
            lineHeight: 1.2
            color: root.failed ? Appearance.colors.colError : Appearance.colors.colOnSurfaceVariant
        }

        Repeater {
            model: root.facts
            delegate: RowLayout {
                id: fact
                required property var modelData
                Layout.fillWidth: true
                spacing: 16
                MaterialSymbol {
                    Layout.alignment: Qt.AlignTop
                    Layout.leftMargin: 3
                    text: fact.modelData.icon
                    iconSize: 22
                    color: Appearance.colors.colOnSurfaceVariant
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 4
                    StyledText {
                        Layout.fillWidth: true
                        text: fact.modelData.title
                        wrapMode: Text.Wrap
                        font.weight: Font.Medium
                        color: Appearance.m3colors.m3onSurface
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: fact.modelData.text
                        wrapMode: Text.Wrap
                        lineHeight: 1.2
                        color: Appearance.colors.colOnSurfaceVariant
                    }
                }
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            visible: root.progress >= 0
            spacing: 8
            StyledProgressBar {
                Layout.fillWidth: true
                value: Math.max(0, root.progress)
            }
            StyledText {
                text: root.status
                font.pixelSize: Appearance.font.pixelSize.smaller
                color: Appearance.colors.colSubtext
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.topMargin: 4
            spacing: 8
            DialogButton {
                visible: root.other !== "" && root.progress < 0
                buttonText: root.other
                onClicked: root.othered()
            }
            Item { Layout.fillWidth: true }
            DialogButton {
                id: cancelButton
                visible: root.cancel !== ""
                buttonText: root.cancel
                onClicked: root.cancelled()
            }
            DialogButton {
                id: acceptButton
                visible: root.accept !== "" && root.progress < 0
                buttonText: root.accept
                colBackground: Appearance.colors.colPrimary
                colBackgroundHover: Appearance.colors.colPrimaryHover
                colRipple: Appearance.colors.colPrimaryActive
                colEnabled: Appearance.colors.colOnPrimary
                onClicked: root.accepted()
            }
        }
    }
}
