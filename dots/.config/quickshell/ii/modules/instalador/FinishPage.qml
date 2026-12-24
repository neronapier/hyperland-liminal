import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

ColumnLayout {
    id: root

    readonly property bool failed: Setup.installError !== ""
    readonly property bool reboot: !root.failed && check.checked

    spacing: 0

    Item { Layout.fillHeight: true; Layout.preferredHeight: 1 }
    MaterialSymbol {
        Layout.alignment: Qt.AlignHCenter
        text: root.failed ? "error" : "check_circle"
        fill: 1
        iconSize: root.failed ? 48 : 72
        color: root.failed ? Appearance.colors.colTertiary : Appearance.colors.colPrimary
    }
    StyledText {
        Layout.fillWidth: true
        Layout.topMargin: 12
        horizontalAlignment: Text.AlignHCenter
        text: Setup.repairing ? (root.failed ? Translation.tr("The system is not repaired yet") : Translation.tr("Your system is repaired"))
            : root.failed ? Translation.tr("Liminal OS was not installed") : Translation.tr("Liminal OS is installed")
        color: Appearance.colors.colOnSurface
        wrapMode: Text.Wrap
        font {
            family: Appearance.font.family.title
            pixelSize: 28
            variableAxes: Appearance.font.variableAxes.title
        }
    }
    StyledText {
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: 640
        Layout.topMargin: 8
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        color: Appearance.colors.colOnSurfaceVariant
        text: root.failed ? Setup.sentence(Setup.installError)
            : Setup.repairing ? Translation.tr("Restart to go back to it, and take out the USB drive when the screen turns off. Your files are as they were.")
            : Translation.tr("Restart to start using it, and take out the USB drive when the screen turns off. You can also stay in this temporary session: nothing you do here is kept.")
    }
    Hint {
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: 640
        Layout.fillWidth: false
        Layout.topMargin: 20
        visible: !root.failed && Setup.signed
        kind: "ok"
        text: Translation.tr("The board has kept the keys of this computer. Most boards turn on Secure Boot by themselves when restarting. If yours does not, turn it on in its settings. Settings › Firmware says how it is.")
    }
    ColumnLayout {
        visible: !root.failed && Setup.warnings.length > 0
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: 640
        Layout.maximumWidth: 640
        Layout.topMargin: 24
        spacing: 8
        StyledText {
            text: Setup.repairing ? Translation.tr("What you should know:") : Translation.tr("Something was left undone:")
            font.weight: Font.DemiBold
            color: Appearance.colors.colOnSurface
        }
        ListView {
            Layout.fillWidth: true
            Layout.preferredHeight: Math.min(contentHeight, 150)
            clip: true
            spacing: 6
            activeFocusOnTab: contentHeight > height
            boundsBehavior: Flickable.StopAtBounds
            model: Setup.warnings
            delegate: Hint {
                required property string modelData
                width: ListView.view.width
                kind: "warn"
                text: modelData
            }
        }
    }
    Check {
        id: check
        visible: !root.failed
        Layout.alignment: Qt.AlignHCenter
        Layout.topMargin: 28
        checked: true
        text: Translation.tr("Restart now")
    }
    LogView {
        visible: root.failed
        Layout.fillWidth: true
        Layout.fillHeight: true
        Layout.preferredHeight: 260
        Layout.maximumHeight: 280
        Layout.topMargin: 20
    }
    SaveLog {
        visible: root.failed && Setup.logPath !== ""
        Layout.fillWidth: true
        Layout.topMargin: 10
        disk: Setup.repairing ? (Repair.system?.disk ?? "") : Setup.diskPath
    }
    Item { Layout.fillHeight: true; Layout.preferredHeight: 1 }
}
