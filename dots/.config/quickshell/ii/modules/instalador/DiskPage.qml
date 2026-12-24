pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets

Item {
    id: root

    // The manual partitioning is a second screen of this same step
    property bool editing: false
    readonly property bool canNext: root.editing ? manualPage.canNext
        : Setup.mode === "manual" ? true
        : Setup.diskReady && Setup.encryptReady && !Setup.planning && Setup.planned !== null
    readonly property string hint: root.editing ? manualPage.hint : ""
    readonly property string hintKind: root.editing ? manualPage.hintKind : "info"

    function goNext() {
        if (Setup.mode !== "manual" || root.editing)
            return false;
        root.editing = true;
        Qt.callLater(manualPage.focusFirst);
        return true;
    }
    function goBack() {
        if (!root.editing)
            return false;
        root.editing = false;
        Qt.callLater(root.focusFirst);
        return true;
    }
    function focusFirst() {
        const i = Math.max(0, Setup.modes.indexOf(Setup.mode));
        (modeRepeater.itemAt(i) ?? diskChoice).forceActiveFocus(Qt.TabFocusReason);
    }
    // Coming back, with other answers since
    Component.onCompleted: if (Setup.mode)
        Setup.replan()

    readonly property var modeTexts: ({
        parallel: { icon: "splitscreen_vertical_add", name: Translation.tr("Install alongside"), text: Translation.tr("Both systems share the disk, and you choose which one to start when turning on the computer.") },
        replace: { icon: "swap_horiz", name: Translation.tr("Replace a partition"), text: Translation.tr("Liminal OS takes the place of a partition, and %1 is lost.") , lost: Translation.tr("everything on it") },
        erase: { icon: "delete_forever", name: Translation.tr("Erase the disk"), text: Translation.tr("Liminal OS takes the whole disk, and %1 is lost."), lost: Translation.tr("everything on it") },
        manual: { icon: "tune", name: Translation.tr("Manual partitioning"), text: Translation.tr("You create, delete and choose the partitions yourself.") }
    })

    ManualPage {
        id: manualPage
        anchors.fill: parent
        visible: root.editing
        enabled: visible
    }

    ColumnLayout {
        anchors.fill: parent
        visible: !root.editing
        enabled: visible
        spacing: 8

        RowLayout {
            spacing: 12
            StyledText {
                text: Translation.tr("Choose a disk:")
                color: Appearance.colors.colOnSurface
            }
            Choice {
                id: diskChoice
                Layout.preferredWidth: 540
                placeholder: Translation.tr("No disk can be used")
                options: Setup.disks.map(d => ({
                    key: d.path,
                    name: Setup.diskName(d),
                    detail: d.blocked,
                    disabled: d.blocked !== "",
                    icon: d.removable ? "usb" : "hard_drive"
                }))
                value: Setup.diskPath
                onChosen: key => { if (key !== Setup.diskPath) Setup.chooseDisk(key) }
            }
            Item { Layout.fillWidth: true }
            StyledText {
                text: ["UEFI", ({ gpt: "GPT", dos: "MBR" })[Setup.disk?.table] ?? Translation.tr("No partition table")].join("  ·  ")
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
            }
            ActionButton {
                implicitWidth: 38
                symbol: "refresh"
                enabled: !Setup.loading
                Accessible.name: Translation.tr("Look for disks again")
                onClicked: Setup.load()
                StyledToolTip { text: Translation.tr("Look for disks again") }
            }
        }

        ColumnLayout {
            spacing: 2
            RowLayout {
                id: notShared
                visible: Setup.shareProblem !== "" && !Setup.modes.includes("parallel")
                Layout.fillWidth: true
                Layout.minimumHeight: 48
                spacing: 14
                Accessible.role: Accessible.StaticText
                Accessible.name: `${root.modeTexts.parallel.name}. ${Setup.shareProblem}`
                MaterialSymbol {
                    Layout.leftMargin: 14
                    text: "block"
                    iconSize: 20
                    color: Appearance.colors.colOnSurfaceVariant
                }
                MaterialSymbol {
                    text: root.modeTexts.parallel.icon
                    iconSize: 26
                    color: Appearance.colors.colOnSurfaceVariant
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.rightMargin: 14
                    spacing: 0
                    StyledText {
                        text: Translation.tr("%1 is not possible on this disk").arg(root.modeTexts.parallel.name)
                        color: Appearance.colors.colOnSurfaceVariant
                        font.weight: Font.DemiBold
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: Setup.shareProblem
                        font.pixelSize: Appearance.font.pixelSize.smallie
                        color: Appearance.colors.colOnSurfaceVariant
                        wrapMode: Text.Wrap
                    }
                }
            }
            Repeater {
                id: modeRepeater
                model: Setup.modes
                delegate: AbstractButton {
                    id: option
                    required property string modelData
                    required property int index
                    readonly property var texts: root.modeTexts[modelData]
                    readonly property bool on: Setup.mode === modelData
                    Layout.fillWidth: true
                    implicitHeight: 48
                    activeFocusOnTab: on || (Setup.mode === "" && index === 0)
                    focusPolicy: Qt.StrongFocus
                    Accessible.role: Accessible.RadioButton
                    Accessible.name: texts.name
                    checked: on
                    onClicked: if (!on) Setup.chooseMode(modelData)
                    function go(i) {
                        const to = modeRepeater.itemAt((i + modeRepeater.count) % modeRepeater.count);
                        to.forceActiveFocus(Qt.TabFocusReason);
                        to.clicked();
                    }
                    Keys.onDownPressed: go(index + 1)
                    Keys.onUpPressed: go(index - 1)
                    PointingHandInteraction {}

                    background: Rectangle {
                        radius: Appearance.rounding.small
                        color: option.on ? Appearance.colors.colLayer2 : option.hovered ? Appearance.colors.colLayer1Hover : "transparent"
                        border.width: option.visualFocus ? 2 : 0
                        border.color: Appearance.colors.colPrimary
                    }
                    contentItem: RowLayout {
                        spacing: 14
                        Rectangle {
                            Layout.leftMargin: 14
                            implicitWidth: 20
                            implicitHeight: 20
                            radius: 10
                            color: "transparent"
                            border.width: 2
                            border.color: option.on ? Appearance.colors.colPrimary : Appearance.colors.colOnSurfaceVariant
                            Rectangle {
                                anchors.centerIn: parent
                                visible: option.on
                                width: 10
                                height: 10
                                radius: 5
                                color: Appearance.colors.colPrimary
                            }
                        }
                        MaterialSymbol {
                            text: option.texts.icon
                            iconSize: 26
                            color: option.on ? Appearance.colors.colPrimary : Appearance.colors.colOnSurfaceVariant
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            spacing: 0
                            StyledText {
                                text: option.texts.name
                                color: Appearance.colors.colOnSurface
                                font.weight: Font.DemiBold
                            }
                            StyledText {
                                Layout.fillWidth: true
                                textFormat: Text.StyledText
                                text: option.texts.lost ? option.texts.text.arg(`<font color="${Appearance.colors.colError}">${option.texts.lost}</font>`) : option.texts.text
                                font.pixelSize: Appearance.font.pixelSize.smallie
                                color: Appearance.colors.colOnSurfaceVariant
                                elide: Text.ElideRight
                            }
                        }
                        Choice {
                            Layout.rightMargin: 8
                            Layout.preferredWidth: 130
                            implicitHeight: 34
                            visible: option.on && option.modelData !== "manual"
                            options: (Setup.info?.filesystems ?? []).map(f => ({ key: f, name: Setup.fsName(f) }))
                            value: Setup.fs
                            onChosen: key => {
                                Setup.fs = key;
                                Setup.replan();
                            }
                        }
                    }
                }
            }
        }

        Item { Layout.fillHeight: true }

        Hint {
            Layout.fillWidth: true
            visible: Setup.shrinksWindows
            kind: "warn"
            text: Translation.tr("The safest way is to shrink Windows from Windows: open «Disk Management», shrink the volume C: and come back here to use that free space. If you do it here, copy your files first and plug in the computer: a power cut halfway can leave Windows and its files unusable.")
            textColor: Appearance.colors.colOnSurface
        }
        EncryptRow {
            Layout.fillWidth: true
            Layout.minimumHeight: 40 // The same with its fields and without them
            visible: Setup.mode !== "" && Setup.mode !== "manual"
        }

        RowLayout {
            visible: Setup.mode === "parallel" || Setup.mode === "replace"
            Layout.fillWidth: true
            spacing: 16
            StyledText {
                text: Setup.mode === "replace" ? Translation.tr("Choose the partition to replace:")
                    : Setup.engineMode === "shrink" ? Translation.tr("Choose what to share, and drag the division in «After»:")
                    : Translation.tr("Choose which space to use:")
                font.weight: Font.DemiBold
                color: Appearance.colors.colOnSurface
            }
            Hint {
                Layout.fillWidth: true
                readonly property bool noCopies: Setup.shrinksWindows && Setup.fs !== "btrfs"
                kind: noCopies ? "warn" : "info"
                text: Setup.mode !== "parallel" ? "" : Setup.shareProblem || (noCopies ? Translation.tr("With %1, a failed update can't be undone. With Btrfs, it can.").arg(Setup.fsName(Setup.fs)) : "")
            }
        }
        DiskBar {
            Layout.fillWidth: true
            label: Translation.tr("Now:")
            labelWidth: 72
            parts: Setup.disk?.parts ?? []
            pickable: Setup.mode === "parallel" ? Setup.canShare : Setup.mode === "replace" ? Setup.canReplace : null
            picked: Setup.mode === "parallel" ? (p => Setup.part ? p.path === Setup.part : p === Setup.hole) : Setup.mode === "replace" ? (p => p.path !== "" && p.path === Setup.part) : null
            onChose: p => Setup.choosePart(p)
        }
        DiskBar {
            Layout.fillWidth: true
            visible: Setup.mode !== "" && Setup.mode !== "manual" && Setup.after.length > 0
            label: Translation.tr("After:")
            labelWidth: 72
            parts: Setup.after
            divided: Setup.engineMode === "shrink" ? Setup.part : ""
            onDivide: bytes => {
                const p = Setup.disk.parts.find(p => p.path === Setup.part);
                const size = Setup.snap(p, bytes);
                if (size !== Setup.partSize) {
                    Setup.partSize = size;
                    Setup.replan();
                }
            }
        }
        ColumnLayout {
            Layout.leftMargin: 72
            Layout.fillHeight: false // Empty, it would take the space above, and everything would jump when a warning came
            Layout.minimumHeight: Setup.shrinksWindows ? 0 : 24 // Always there, so that nothing moves when a warning comes
            visible: Setup.mode !== "" && Setup.mode !== "manual"
            spacing: 4
            Hint {
                Layout.fillWidth: true
                kind: "warn"
                text: Setup.planError
            }
            Repeater { // There is only room for two, or for one with all the rows above; the summary has them all
                id: warnings
                // The first one is about Secure Boot, already said at the start: here, what happens to the disk
                readonly property var all: (Setup.planned?.warnings ?? []).slice(Setup.info?.secureBoot === "on" ? 1 : 0)
                readonly property int room: notShared.visible && Setup.mode === "replace" ? 1 : 2
                model: Setup.shrinksWindows ? [] : all.slice(0, room) // Said above, and there is no room for both
                Hint {
                    required property string modelData
                    required property int index
                    Layout.fillWidth: true
                    kind: "warn"
                    text: index === warnings.room - 1 && warnings.all.length > warnings.room ? `${modelData} ${Translation.tr("(%1 more in the summary)").arg(warnings.all.length - warnings.room)}` : modelData
                }
            }
        }
    }
}
