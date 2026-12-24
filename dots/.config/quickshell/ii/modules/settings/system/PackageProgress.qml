import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.services

/** Under the row that has asked for it: how far a `PackageJob` is, or why it could not be done. */
ColumnLayout {
    id: root
    required property PackageJob job
    /** Under the text of its row; 0 in a dialog. */
    property real indent: 54
    Layout.fillWidth: true
    visible: root.job.busy || root.job.failure.length > 0
    spacing: 0

    ColumnLayout {
        visible: root.job.busy
        Layout.fillWidth: true
        Layout.leftMargin: root.indent
        Layout.rightMargin: root.indent > 0 ? 12 : 0
        Layout.bottomMargin: 10
        spacing: 8
        StyledProgressBar {
            Layout.fillWidth: true
            Layout.preferredHeight: 6
            valueBarHeight: 6
            value: root.job.percent / 100
            Accessible.role: Accessible.ProgressBar
            Accessible.name: status.text
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.minimumHeight: 36
            spacing: 12
            StyledText {
                id: status
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                font.pixelSize: Appearance.font.pixelSize.smallie
                font.features: ({ "tnum": 1 })
                color: Appearance.colors.colOnSurfaceVariant
                text: {
                    switch (root.job.stage) {
                    case "permission": return Translation.tr("Waiting for permission");
                    case "waiting": return Translation.tr("Waiting for another program to finish installing…");
                    case "download": return root.job.total > 0 ? Translation.tr("Downloading: %1 of %2").arg(StringUtils.size(root.job.got)).arg(StringUtils.size(root.job.total)) : Translation.tr("Downloading…");
                    case "copy": return Translation.tr("Keeping a copy of the system…");
                    case "install": return Translation.tr("Installing. Do not turn off the computer.");
                    case "remove": return Translation.tr("Removing. Do not turn off the computer.");
                    case "finish": return Translation.tr("Finishing. Do not turn off the computer.");
                    }
                    return Translation.tr("Checking what is needed…");
                }
            }
            SettingButton {
                visible: root.job.cancellable
                buttonText: Translation.tr("Cancel")
                onClicked: root.job.cancel()
            }
        }
    }
    SettingNotice {
        Layout.leftMargin: root.indent > 0 ? 8 : 0
        Layout.rightMargin: root.indent > 0 ? 8 : 0
        Layout.bottomMargin: 8
        error: !root.job.stale && root.job.code !== "dismissed"
        icon: root.job.stale ? "upgrade" : root.job.code === "dismissed" ? "lock" : "error"
        text: root.job.failure
        SettingButton {
            visible: root.job.stale && !root.job.removing
            // Hidden it would keep the keyboard, and Space would install again.
            enabled: visible
            primary: true
            buttonText: Translation.tr("Update and install")
            onClicked: root.job.install(root.job.packages, true)
        }
        SettingButton {
            symbol: "close"
            tip: Translation.tr("Close")
            onClicked: root.job.clear()
        }
    }
}
