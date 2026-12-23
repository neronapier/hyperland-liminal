pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** The copies of the system, to go back to one. */
SettingPage {
    id: root
    title: Translation.tr("System copies")
    readonly property var status: Programs.status
    readonly property var copies: root.status?.copies ?? []
    loading: root.status === null

    signal restoreAsked(var copy)
    signal forgetAsked(var copy)

    StyledText {
        visible: root.status?.supported ?? false
        Layout.fillWidth: true
        Layout.topMargin: -14
        text: Translation.tr("One is kept before each change of programs. Going back to one leaves the programs and the settings of the system as they were then. Your personal files are not touched.")
        wrapMode: Text.Wrap
        color: Appearance.colors.colOnSurfaceVariant
    }
    SettingNotice {
        icon: "warning"
        text: root.status !== null && !root.status.supported
            ? Translation.tr("This disk uses %1, which cannot keep copies: there is no going back after installing or updating. They need the system to be installed on btrfs, which is what the installer proposes.").replace("%1", root.status.filesystem) : ""
    }

    SettingGroup {
        visible: root.copies.length > 0
        Repeater {
            model: root.copies
            SettingRow {
                id: row
                required property var modelData
                readonly property bool inUse: root.status.running === row.modelData.id
                icon: ({ update: "upgrade", install: "download", remove: "delete", repair: "build", restore: "history" })[row.modelData.reason] ?? "history"
                title: Programs.date(row.modelData.time)
                subtitle: {
                    const p = row.modelData.packages;
                    const what = ({
                        update: Translation.tr("Before updating the system"),
                        install: Translation.tr("Before installing %1").replace("%1", Programs.titleOf(p)),
                        remove: Translation.tr("Before removing %1").replace("%1", Programs.titleOf(p)),
                        repair: Translation.tr("Before repairing"),
                        restore: Translation.tr("What there was before going back")
                    })[row.modelData.reason] ?? "";
                    return row.modelData.size > 0 ? `${what} · ${Programs.size(row.modelData.size)}` : what;
                }
                StyledText {
                    visible: row.inUse
                    text: Translation.tr("In use")
                    font.weight: Font.Medium
                    color: Appearance.colors.colPrimary
                }
                SettingButton {
                    buttonText: row.inUse ? Translation.tr("Stay with this one") : Translation.tr("Go back")
                    enabled: !Programs.busy && root.status.elsewhere !== "restored"
                    Accessible.description: row.title
                    onClicked: root.restoreAsked(row.modelData)
                }
                SettingButton {
                    symbol: "delete"
                    tip: Translation.tr("Delete this copy")
                    enabled: !Programs.busy && !row.inUse
                    onClicked: root.forgetAsked(row.modelData)
                }
            }
        }
    }
    StyledText {
        visible: root.copies.length > 0
        Layout.fillWidth: true
        Layout.topMargin: -12
        text: Translation.tr("If the computer does not start, they are also in the startup menu, under “Go back to an earlier copy”. The oldest are deleted by themselves: at most three of updates and three of other changes are kept, up to %1.").replace("%1", Programs.size(root.status?.limit ?? 0))
        wrapMode: Text.Wrap
        font.pixelSize: Appearance.font.pixelSize.smallie
        color: Appearance.colors.colOnSurfaceVariant
    }
    EmptyState {
        Layout.alignment: Qt.AlignHCenter
        Layout.topMargin: 60
        visible: (root.status?.supported ?? false) && root.copies.length === 0
        icon: "history"
        title: Translation.tr("There are no copies yet")
        text: Translation.tr("The first one will be made when you install, remove or update something.")
    }
}
