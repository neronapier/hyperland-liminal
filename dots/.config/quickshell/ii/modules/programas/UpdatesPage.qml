pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** What there is to update, how much it takes and what happens afterwards. */
Item {
    id: root
    readonly property var info: Programs.updates
    readonly property int count: root.info?.count ?? 0
    readonly property var programs: (root.info?.items ?? []).filter(i => i.id.length > 0)
    readonly property var components: (root.info?.items ?? []).filter(i => i.id.length === 0)
    readonly property var status: Programs.status
    readonly property var pacnew: root.status?.pacnew ?? []
    /** What has happened with the repository of Liminal OS: `refused` is serious; `away`, only a wait. */
    readonly property string ours: root.info?.ours ?? ""
    readonly property string awayText: root.ours === "away" ? Translation.tr("The server of Liminal OS does not answer. Its own updates will come later.") : ""
    property bool showAll: false
    readonly property real side: Math.max(28, (width - 1080) / 2)
    readonly property var rows: [...root.programs, ...(root.showAll || root.programs.length === 0 ? root.components : [])]

    readonly property string sizes: {
        if (root.count === 0) return "";
        const download = root.info.download > 0 ? Translation.tr("%1 to download").replace("%1", Programs.size(root.info.download)) : Translation.tr("Already downloaded");
        const change = Math.abs(root.info.change) < 1000000 ? ""
            : (root.info.change > 0 ? Translation.tr("the system will take up %1 more") : Translation.tr("the system will take up %1 less")).replace("%1", Programs.size(root.info.change));
        return change.length > 0 ? `${download}; ${change}.` : `${download}.`;
    }

    ListView {
        id: list
        anchors.fill: parent
        visible: root.count > 0 || Programs.updatesError.length > 0 || (root.info?.error ?? "").length > 0 || root.ours === "refused"
        clip: true
        topMargin: 24
        bottomMargin: 28
        boundsBehavior: Flickable.StopAtBounds
        model: root.rows
        keyNavigationEnabled: true
        activeFocusOnTab: count > 0
        currentIndex: -1
        onActiveFocusChanged: if (activeFocus && currentIndex < 0) currentIndex = 0
        highlightMoveDuration: 0
        ScrollBar.vertical: StyledScrollBar {}

        header: ColumnLayout {
            x: root.side
            width: list.width - root.side * 2
            spacing: 16

            GridLayout {
                Layout.fillWidth: true
                columns: list.width < 620 ? 1 : 2
                columnSpacing: 16
                rowSpacing: 14
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 4
                    PageTitle {
                        text: root.count > 0 ? Programs.count(root.count, Translation.tr("1 update"), Translation.tr("%1 updates")) : Translation.tr("Updates")
                    }
                    StyledText {
                        Layout.fillWidth: true
                        visible: text.length > 0
                        text: root.sizes
                        wrapMode: Text.Wrap
                        color: Appearance.colors.colOnSurfaceVariant
                    }
                }
                RowLayout {
                    Layout.fillWidth: false
                    spacing: 6
                    SettingButton {
                        symbol: "refresh"
                        tip: Translation.tr("Check again")
                        enabled: !Programs.checking && !Programs.busy
                        onClicked: Programs.refresh(true)
                    }
                    SettingButton {
                        visible: root.count > 0
                        primary: true
                        implicitHeight: 40
                        buttonText: Translation.tr("Update everything")
                        enabled: !Programs.busy
                        onClicked: {
                            root.forceActiveFocus(); // The button is turned off, and the keyboard would jump to the list
                            Programs.update();
                        }
                    }
                }
            }
            SettingNotice {
                error: Programs.updatesError.length > 0
                icon: "wifi_off"
                text: Programs.updatesError.length > 0 ? Programs.updatesError
                    : (root.info?.error ?? "").length > 0 ? Translation.tr("The servers cannot be reached. This is what was known the last time.") : ""
            }
            SettingNotice {
                error: true
                icon: "gpp_bad"
                text: root.ours === "refused" ? Translation.tr("The signature of the Liminal OS updates is not valid: someone may have changed them on the way. They have not been used and nothing of theirs will be installed. The rest is updated normally.") : ""
            }
            StyledText {
                Layout.fillWidth: true
                visible: text.length > 0
                text: root.awayText
                wrapMode: Text.Wrap
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
            }
            // What will happen, before pressing the button
            ColumnLayout {
                visible: root.count > 0
                Layout.fillWidth: true
                spacing: 6
                Fact {
                    visible: root.status !== null && root.info?.system > 0
                    symbol: root.status?.supported ? "history" : "warning"
                    text: root.status?.supported ? Translation.tr("A copy of the system is kept first, to be able to go back.")
                        : Translation.tr("This disk uses %1, which cannot keep copies of the system: if something goes wrong, there is no going back.").replace("%1", root.status?.filesystem ?? "")
                }
                Fact {
                    visible: (root.info?.reboot ?? []).length > 0
                    symbol: "restart_alt"
                    text: root.info?.reboot.includes("kernel") ? Translation.tr("It will have to be restarted at the end: the kernel changes.")
                        : root.info?.reboot.includes("driver") ? Translation.tr("It will have to be restarted at the end: the graphics driver changes.")
                        : Translation.tr("It should be restarted at the end: basic parts of the system change.")
                }
            }
            Firmware {}
            Item { implicitHeight: 1 }
        }

        delegate: ProgramRow {
            required property var modelData
            required property int index
            width: list.width
            side: root.side - 12
            clickable: false
            program: modelData
            current: list.activeFocus && ListView.isCurrentItem
            subtitle: (modelData.old ?? "").length > 0 && modelData.new.length > 0 && modelData.old !== modelData.new ? `${modelData.old} → ${modelData.new}` : modelData.new.length === 0 ? "" : Translation.tr("New: %1").replace("%1", modelData.new)
            detail: modelData.download > 0 ? Programs.size(modelData.download) : ""
        }

        footer: ColumnLayout {
            x: root.side
            width: list.width - root.side * 2
            spacing: 16
            SettingButton {
                visible: root.programs.length > 0 && root.components.length > 0
                Layout.topMargin: 10
                symbol: root.showAll ? "expand_less" : "expand_more"
                buttonText: root.showAll ? Translation.tr("Hide the system components")
                    : Programs.count(root.components.length, Translation.tr("And 1 system component"), Translation.tr("And %1 system components"))
                onClicked: root.showAll = !root.showAll
            }
            Leftovers {}
        }
    }

    ColumnLayout {
        anchors.centerIn: parent
        width: Math.min(560, parent.width - 56)
        visible: !list.visible
        spacing: 28
        EmptyState {
            Layout.alignment: Qt.AlignHCenter
            Layout.fillWidth: true
            icon: Programs.checking && root.info === null ? "sync" : "check"
            title: Programs.checking ? Translation.tr("Checking…") : Translation.tr("Everything is up to date")
            SettingButton {
                symbol: "refresh"
                buttonText: Translation.tr("Check again")
                enabled: !Programs.checking && !Programs.busy
                onClicked: Programs.refresh(true)
            }
        }
        StyledText {
            Layout.fillWidth: true
            visible: text.length > 0
            horizontalAlignment: Text.AlignHCenter
            text: root.awayText
            wrapMode: Text.Wrap
            font.pixelSize: Appearance.font.pixelSize.smallie
            color: Appearance.colors.colOnSurfaceVariant
        }
        Firmware {}
        Leftovers {}
    }

    // It is not part of «Update everything»: it has other risks, and its own page
    component Firmware: SettingNotice {
        readonly property int devices: root.status?.firmware ?? 0
        icon: "memory"
        text: devices > 0 ? Programs.count(devices, Translation.tr("There is new firmware for 1 device. It is updated separately, from Settings."), Translation.tr("There is new firmware for %1 devices. It is updated separately, from Settings.")) : ""
        SettingButton {
            primary: true
            buttonText: Translation.tr("See it")
            onClicked: Quickshell.execDetached(["liminal", "settings", "firmware"])
        }
    }

    component Fact: RowLayout {
        property alias symbol: symbolItem.text
        property alias text: textItem.text
        Layout.fillWidth: true
        spacing: 10
        MaterialSymbol {
            id: symbolItem
            Layout.alignment: Qt.AlignTop
            iconSize: 20
            color: Appearance.colors.colOnSurfaceVariant
        }
        StyledText {
            id: textItem
            Layout.fillWidth: true
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurface
        }
    }

    component Leftovers: SettingGroup {
        visible: root.pacnew.length > 0
        Layout.topMargin: 12
        title: Translation.tr("Settings files to review")
        description: Translation.tr("An update brought a new version of files that had been changed on this computer. Yours are still the ones in use; the new one is next to each, ending in .pacnew.")
        Repeater {
            model: root.pacnew
            SettingRow {
                required property string modelData
                icon: "description"
                title: modelData.replace(/\.pacnew$/, "")
            }
        }
    }
}
