import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/** Dialog inside the window, so it can never be bigger than the screen. */
Popup {
    id: root

    property string title: ""
    property string icon: ""
    property string acceptText: Translation.tr("OK")
    property string rejectText: Translation.tr("Cancel")
    property bool danger: false
    property bool canAccept: true
    default property alias content: column.data
    signal accepted

    parent: Overlay.overlay
    anchors.centerIn: parent
    width: 440
    height: Math.min(implicitHeight, (parent?.height ?? 690) - 32)
    modal: true
    focus: true
    padding: 24
    closePolicy: Popup.CloseOnEscape

    // So that it can be seen which one answers to the keyboard; a dialog with fields takes the focus afterwards.
    onAboutToShow: (root.danger ? rejectButton : acceptButton).forceActiveFocus(Qt.TabFocusReason)

    function accept() {
        if (!root.canAccept)
            return;
        root.close();
        root.accepted();
    }

    Overlay.modal: Rectangle {
        color: Appearance.colors.colScrim
        radius: Appearance.rounding.windowRounding
    }
    enter: Transition {
        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 160; easing.type: Easing.OutCubic }
        NumberAnimation { property: "scale"; from: 0.96; to: 1; duration: 200; easing.type: Easing.OutCubic }
    }
    exit: Transition {
        NumberAnimation { property: "opacity"; to: 0; duration: 100 }
    }
    background: Rectangle {
        radius: Appearance.rounding.large
        color: Appearance.m3colors.m3surfaceContainerHigh
        border.width: 1
        border.color: Appearance.colors.colOutlineVariant
    }

    contentItem: FocusScope {
        focus: true
        implicitHeight: outer.implicitHeight
        // What erases needs its own button pressed
        Keys.onReturnPressed: if (!root.danger) root.accept()
        Keys.onEnterPressed: if (!root.danger) root.accept()
        ColumnLayout {
            id: outer
            anchors.fill: parent
            spacing: 16
            RowLayout {
                spacing: 12
                MaterialSymbol {
                    visible: root.icon !== ""
                    text: root.icon
                    iconSize: 26
                    color: root.danger ? Appearance.colors.colError : Appearance.colors.colPrimary
                }
                StyledText {
                    Layout.fillWidth: true
                    text: root.title
                    color: Appearance.colors.colOnSurface
                    wrapMode: Text.Wrap
                    font {
                        family: Appearance.font.family.title
                        pixelSize: Appearance.font.pixelSize.title
                        variableAxes: Appearance.font.variableAxes.title
                    }
                }
            }
            ColumnLayout {
                id: column
                Layout.fillWidth: true
                spacing: 12
            }
            RowLayout {
                Layout.topMargin: 4
                Layout.alignment: Qt.AlignRight
                spacing: 8
                ActionButton {
                    id: rejectButton
                    buttonText: root.rejectText
                    focus: root.danger
                    onClicked: root.close()
                }
                ActionButton {
                    id: acceptButton
                    buttonText: root.acceptText
                    primary: !root.danger
                    danger: root.danger
                    focus: !root.danger
                    enabled: root.canAccept
                    onClicked: root.accept()
                }
            }
        }
    }
}
