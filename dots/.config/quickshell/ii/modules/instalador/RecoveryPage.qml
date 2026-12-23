import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system

/** The recovery key of the disk, once: when going on it is forgotten. */
ColumnLayout {
    id: root
    readonly property bool ready: check.checked

    spacing: 0

    Item { Layout.fillHeight: true; Layout.preferredHeight: 1 }
    ColumnLayout {
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: 640
        Layout.maximumWidth: 640
        spacing: 16
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 6
            PageTitle {
                Layout.fillWidth: true
                text: Translation.tr("Keep the recovery key of the disk")
            }
            StyledText {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                color: Appearance.colors.colOnSurfaceVariant
                text: Translation.tr("If you forget the password of the disk, this key opens it. Without either of them, everything on it is lost. It will not be shown again.")
            }
        }
        RecoveryKey {
            id: recovery
            Layout.fillWidth: true
            key: Setup.recovery
            computer: Setup.hostname
            disk: Setup.diskPath
        }
        Check {
            id: check
            checked: recovery.savedIn.length > 0
            Layout.fillWidth: true
            Layout.leftMargin: -8
            text: Translation.tr("I have written it down or saved it")
            detail: Translation.tr("Keep it away from the computer: whoever has it can open the disk")
        }
    }
    Item { Layout.fillHeight: true; Layout.preferredHeight: 1 }

    function focusFirst() {
        check.forceActiveFocus(Qt.TabFocusReason);
    }
}
