pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

ColumnLayout {
    id: root

    readonly property bool canNext: true
    readonly property var gpus: Setup.info?.gpus ?? []
    // Con dos, manda la que puede usar el controlador nuevo.
    readonly property var gpu: root.gpus.find(g => g.offer) ?? root.gpus.find(g => g.driver.startsWith("nvidia")) ?? null
    /** Lo que ocupa su controlador. */
    readonly property var driver: root.sizes[root.gpu?.driver] ?? null
    readonly property var packages: Setup.info?.packages ?? []
    readonly property var sizes: Setup.info?.sizes ?? ({})
    readonly property var chosen: [
        ...root.packages.filter(p => Setup.packages.includes(p.key)),
        ...(Setup.nvidia ? [root.driver] : []),
        ...(Setup.games ? [root.sizes.games] : []),
        ...(["ja", "ko", "zh"].includes(Setup.locale.split("_")[0]) ? [root.sizes.letters] : []) // The engine adds their letters
    ].filter(p => p)
    function sum(key) {
        return Setup.size(root.chosen.reduce((sum, p) => sum + p[key], 0));
    }
    readonly property string hint: Setup.online && root.chosen.length > 0 ? Translation.tr("About %1 will be downloaded, besides the latest updates. Installed, they take %2.").arg(root.sum("download")).arg(root.sum("size")) : ""

    spacing: 12

    StyledText {
        Layout.fillWidth: true
        text: Translation.tr("Umbra, the browser, the files and everything needed are already included. Choose what else you want; it can also be installed later.")
        color: Appearance.colors.colOnSurfaceVariant
        wrapMode: Text.Wrap
    }
    RowLayout {
        visible: !Setup.online
        spacing: 12
        Hint {
            Layout.fillWidth: true
            text: Translation.tr("Without Internet nothing can be added now. Connect, or go on and install it later.")
        }
        ActionButton {
            symbol: "refresh"
            enabled: !Setup.loading
            buttonText: Translation.tr("Try again")
            onClicked: Setup.load()
        }
    }

    Rectangle {
        Layout.fillWidth: true
        Layout.fillHeight: true
        radius: Appearance.rounding.normal
        color: Appearance.colors.colLayer1
        clip: true

        Flickable {
            id: flick
            anchors.fill: parent
            anchors.margins: 10
            contentHeight: list.implicitHeight
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: StyledScrollBar { policy: flick.contentHeight > flick.height ? ScrollBar.AlwaysOn : ScrollBar.AlwaysOff }

            // What is reached with the keyboard has to be seen
            function show(item) {
                const y = item.mapToItem(list, 0, 0).y;
                contentY = Math.max(0, Math.min(Math.max(contentY, y + item.height - height), y));
            }

            ColumnLayout {
                id: list
                width: flick.width - 12
                spacing: 4

                component Group: RowLayout {
                    id: group
                    property alias text: name.text
                    property bool first: false
                    Layout.fillWidth: true
                    Layout.leftMargin: 8
                    Layout.rightMargin: 8
                    Layout.topMargin: 8
                    Layout.bottomMargin: 2
                    StyledText {
                        id: name
                        Layout.fillWidth: true
                        color: Appearance.colors.colPrimary
                        font.weight: Font.DemiBold
                    }
                    StyledText {
                        visible: group.first // What the numbers of the column are
                        text: Translation.tr("Download size")
                        font.pixelSize: Appearance.font.pixelSize.smallie
                        color: Appearance.colors.colOnSurfaceVariant
                    }
                }

                Group {
                    visible: root.gpu !== null
                    first: true
                    text: Translation.tr("Graphics card")
                }
                Check {
                    visible: root.gpu !== null
                    enabled: Setup.online && (root.gpu?.offer ?? false)
                    Layout.fillWidth: true
                    text: Translation.tr("NVIDIA driver")
                    detail: root.gpu?.driver === "nvidia-580" && !root.gpu.offer ? Translation.tr("The one for your %1 is in the Liminal OS repository, which is not available yet. The free one, already included, will be used.").arg(root.gpu.name)
                        : root.gpu?.driver === "nvidia-legacy" ? Translation.tr("%1 is too old for the current driver. The free one, already included, will be used.").arg(root.gpu.name) : Translation.tr("For your %1. Recommended: without it, games and videos are slower.").arg(root.gpu?.name ?? "")
                    trailing: root.gpu?.offer && root.driver ? Setup.size(root.driver.download) : ""
                    checked: Setup.nvidia
                    onToggled: Setup.nvidia = checked
                    onActiveFocusChanged: if (activeFocus) flick.show(this)
                }
                Group {
                    first: root.gpu === null
                    text: Translation.tr("Games")
                }
                Check {
                    id: games
                    enabled: Setup.online
                    Layout.fillWidth: true
                    text: Translation.tr("Ready to play")
                    detail: Translation.tr("Steam, compatibility with Windows games and tools to play better")
                    trailing: root.sizes.games ? Setup.size(root.sizes.games.download) : ""
                    checked: Setup.games
                    onToggled: Setup.games = checked
                    onActiveFocusChanged: if (activeFocus) flick.show(this)
                }
                Group {
                    visible: root.packages.length > 0
                    text: Translation.tr("More programs")
                }
                Repeater {
                    model: root.packages
                    Check {
                        required property var modelData
                        Layout.fillWidth: true
                        enabled: Setup.online
                        text: modelData.name
                        detail: modelData.about
                        trailing: Setup.size(modelData.download)
                        checked: Setup.online && Setup.packages.includes(modelData.key)
                        onToggled: Setup.packages = checked ? [...Setup.packages, modelData.key] : Setup.packages.filter(k => k !== modelData.key)
                        onActiveFocusChanged: if (activeFocus) flick.show(this)
                    }
                }
            }
        }
    }
}
