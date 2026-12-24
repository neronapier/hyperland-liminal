import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import qs.services

/** A window inside the window: Escape and clicking outside cancel, Enter accepts. */
Popup {
    id: root
    property string title
    property string description
    property string acceptText: Translation.tr("Save")
    property string cancelText: Translation.tr("Cancel")
    property bool acceptEnabled: true
    property bool danger: false
    property bool busy: false
    property string error
    property bool showAccept: true
    property bool showCancel: true
    /** What its button does instead of closing, in those with several steps. */
    property var back: null
    property real dialogWidth: 440
    default property alias fields: fieldColumn.data

    signal accepted()

    // Enter can arrive twice, from the field and from the dialog.
    property bool sent: false
    function submit() {
        if (!root.showAccept || !root.acceptEnabled || root.busy || root.sent) return;
        root.sent = true;
        Qt.callLater(() => root.sent = false);
        root.accepted();
    }

    parent: Overlay.overlay
    anchors.centerIn: parent
    modal: true
    focus: true
    padding: 24
    width: Math.min(root.dialogWidth, (parent?.width ?? 600) - 40)
    height: Math.min(implicitHeight, (parent?.height ?? 500) - 40)
    closePolicy: root.busy ? Popup.NoAutoClose : Popup.CloseOnEscape | Popup.CloseOnPressOutside

    enter: Transition {
        NumberAnimation { property: "opacity"; from: 0; to: 1; duration: 160; easing.type: Easing.OutCubic }
        NumberAnimation { property: "scale"; from: 0.97; to: 1; duration: 160; easing.type: Easing.OutCubic }
    }
    exit: Transition {
        NumberAnimation { property: "opacity"; to: 0; duration: 110; easing.type: Easing.OutCubic }
    }
    Overlay.modal: Rectangle {
        color: Appearance.colors.colScrim
        Behavior on opacity { NumberAnimation { duration: 150 } }
    }
    background: Rectangle {
        radius: Appearance.rounding.large
        color: Appearance.m3colors.m3surfaceContainerHigh
    }

    // Without fields, Enter also accepts; what deletes has to be chosen.
    onAboutToShow: (root.danger ? cancelButton : root.contentItem).forceActiveFocus(Qt.PopupFocusReason)

    // A closed drop-down swallows Enter
    readonly property Item focused: contentItem.Window.activeFocusItem
    Shortcut {
        sequences: ["Return", "Enter"]
        enabled: root.opened && root.focused instanceof ComboBox && !root.focused.popup.visible
        onActivated: root.submit()
    }

    contentItem: ColumnLayout {
        spacing: 16
        // Said when the keyboard comes in. All in the name: Orca repeats the description of a dialog.
        Accessible.role: Accessible.Dialog
        Accessible.name: [root.title, root.description].filter(t => t.length > 0).join("\n")
        Keys.onReturnPressed: root.submit()
        Keys.onEnterPressed: root.submit()

        ColumnLayout {
            Layout.fillWidth: true
            spacing: 6
            StyledText {
                Layout.fillWidth: true
                text: root.title
                textFormat: Text.PlainText
                font.family: Appearance.font.family.title
                font.pixelSize: Appearance.font.pixelSize.title
                font.variableAxes: Appearance.font.variableAxes.title
                color: Appearance.colors.colOnSurface
                wrapMode: Text.Wrap
            }
            StyledText {
                Layout.fillWidth: true
                visible: root.description.length > 0
                text: root.description
                textFormat: Text.PlainText
                color: Appearance.colors.colOnSurfaceVariant
                wrapMode: Text.Wrap
            }
        }
        StyledFlickable {
            Layout.fillWidth: true
            Layout.fillHeight: true
            visible: fieldColumn.implicitHeight > 0
            implicitHeight: fieldColumn.implicitHeight
            contentHeight: fieldColumn.implicitHeight
            clip: contentHeight > height
            interactive: contentHeight > height
            ColumnLayout {
                id: fieldColumn
                width: parent.width
                spacing: 12
            }
        }
        SettingNotice {
            error: true
            text: root.error
        }
        RowLayout {
            Layout.fillWidth: true
            spacing: 8
            MaterialLoadingIndicator {
                visible: root.busy
                loading: visible
                implicitSize: 32
            }
            Item { Layout.fillWidth: true }
            SettingButton {
                id: cancelButton
                visible: root.showCancel
                buttonText: root.cancelText
                enabled: !root.busy
                onClicked: root.back ? root.back() : root.close()
            }
            SettingButton {
                visible: root.showAccept
                primary: true
                buttonText: root.acceptText
                enabled: root.acceptEnabled && !root.busy
                colBackground: root.danger ? Appearance.colors.colError : Appearance.colors.colPrimary
                colBackgroundHover: root.danger ? Appearance.colors.colErrorHover : Appearance.colors.colPrimaryHover
                colText: !enabled ? ColorUtils.transparentize(Appearance.colors.colOnSurface, 0.55) : root.danger ? Appearance.colors.colOnError : Appearance.colors.colOnPrimary
                onClicked: root.submit()
            }
        }
    }
}
