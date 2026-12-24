import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.services
import qs.modules.common
import qs.modules.common.widgets

ColumnLayout {
    id: root

    readonly property bool usable: Setup.info !== null && Setup.info.uefi && Setup.disks.some(d => !d.blocked)
    readonly property bool canNext: root.usable
    readonly property bool secureBoot: Setup.info?.secureBoot === "on"
    readonly property var notices: {
        const i = Setup.info;
        if (!i)
            return [];
        const list = [];
        if (!i.uefi)
            list.push({ kind: "warn", text: Translation.tr("This computer started in BIOS mode. Liminal OS needs UEFI: turn it on in the firmware settings and start again from the USB drive.") });
        if (Setup.disks.length === 0)
            list.push({ kind: "warn", text: Translation.tr("No disk was found. Check that it is connected, and that the firmware is not using it in RAID mode.") });
        else if (!Setup.disks.some(d => !d.blocked))
            list.push({ kind: "warn", text: Translation.tr("No disk can be used. At least %1 are needed on one that is not in use.").arg(Setup.size(i.min)) });
        if (i.ram < 3.5 * Setup.gib)
            list.push({ kind: "warn", text: Translation.tr("This computer has %1 of memory. 4 GiB or more are recommended.").arg(Setup.size(i.ram)) });
        if (Battery.available && !Battery.isPluggedIn && !Battery.isFull)
            list.push({ kind: "warn", text: Translation.tr("It is running on battery. Plug it in so that it does not turn off halfway.") });
        if (!i.online)
            list.push({ kind: "info", text: Translation.tr("There is no Internet. The system can be installed anyway, but not the additional programs or the NVIDIA driver."), connect: true });
        return list;
    }

    signal repairAsked

    function focusFirst() {
        language.forceActiveFocus();
    }

    spacing: 0

    Item { Layout.fillHeight: true; Layout.preferredHeight: 1 }
    StyledText {
        Layout.fillWidth: true
        horizontalAlignment: Text.AlignHCenter
        text: Translation.tr("Welcome to the Liminal OS installer")
        color: Appearance.colors.colOnSurface
        wrapMode: Text.Wrap
        font {
            family: Appearance.font.family.title
            pixelSize: 28
            variableAxes: Appearance.font.variableAxes.title
        }
    }
    StyledText {
        Layout.fillWidth: true
        Layout.topMargin: 6
        horizontalAlignment: Text.AlignHCenter
        text: Translation.tr("It will ask you a few questions and set up Liminal OS on this computer.")
        color: Appearance.colors.colOnSurfaceVariant
        wrapMode: Text.Wrap
    }
    Illustration {
        id: drawing
        visible: root.notices.length + (root.secureBoot ? 2 : 0) < 3 // What it says matters more
        Layout.alignment: Qt.AlignHCenter
        Layout.topMargin: 24
        Layout.bottomMargin: 24
    }
    Choice {
        id: language
        Layout.topMargin: drawing.visible ? 0 : 24
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: 480
        symbol: "translate"
        enabled: Setup.info !== null
        placeholder: Setup.infoError ? "—" : Translation.tr("Looking at this computer…")
        options: Setup.localeNames
        value: Setup.locale
        onChosen: key => {
            Setup.localeChosen = true;
            Setup.chooseLocale(key);
        }
    }

    ColumnLayout {
        Layout.alignment: Qt.AlignHCenter
        Layout.topMargin: 20
        Layout.preferredWidth: 640
        Layout.fillWidth: false
        spacing: 8

        Rectangle {
            Layout.fillWidth: true
            visible: root.secureBoot
            implicitHeight: secure.implicitHeight + 24
            radius: Appearance.rounding.normal
            color: Appearance.colors.colTertiaryContainer
            RowLayout {
                id: secure
                anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; margins: 16 }
                spacing: 14
                MaterialSymbol {
                    Layout.alignment: Qt.AlignTop
                    text: "lock"
                    fill: 1
                    iconSize: 24
                    color: Appearance.colors.colOnTertiaryContainer
                }
                ColumnLayout {
                    spacing: 3
                    StyledText {
                        Layout.fillWidth: true
                        text: Translation.tr("Secure Boot is on, with the keys of others")
                        color: Appearance.colors.colOnTertiaryContainer
                        font.weight: Font.Medium
                        wrapMode: Text.Wrap
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: Translation.tr("Liminal OS will not start like that. In the settings of the board (usually Del or F2 when turning on), turn Secure Boot off, or put it in «Setup Mode» and start the USB again: the installer will save the keys of this computer. If Windows uses BitLocker, save its recovery key first.")
                        color: Appearance.colors.colOnTertiaryContainer
                        font.pixelSize: Appearance.font.pixelSize.smallie
                        lineHeight: 1.1
                        wrapMode: Text.Wrap
                    }
                }
            }
        }
        Repeater {
            model: root.notices
            delegate: RowLayout {
                id: notice
                required property var modelData
                spacing: 12
                Hint {
                    Layout.fillWidth: true
                    kind: notice.modelData.kind
                    text: notice.modelData.text
                }
                ActionButton {
                    visible: notice.modelData.connect ?? false
                    implicitHeight: 34
                    symbol: "wifi"
                    buttonText: Translation.tr("Connect")
                    onClicked: Quickshell.execDetached(["qs", "-c", "ii", "ipc", "call", "sidebarRight", "open"])
                }
            }
        }
        RowLayout {
            visible: Setup.infoError !== ""
            spacing: 12
            Hint {
                Layout.fillWidth: true
                kind: "warn"
                text: Setup.infoError
            }
            ActionButton {
                implicitHeight: 34
                symbol: "refresh"
                buttonText: Translation.tr("Try again")
                onClicked: Setup.load()
            }
        }
        Hint {
            Layout.alignment: Qt.AlignHCenter
            Layout.fillWidth: false
            visible: Setup.info !== null && Setup.infoError === "" && root.notices.length === 0 && !root.secureBoot
            kind: "ok"
            text: Translation.tr("This computer is ready to install Liminal OS.")
        }
        Rectangle { // It does not depend on whether there is a disk where to install
            Layout.fillWidth: true
            Layout.topMargin: 12
            visible: Setup.info?.uefi ?? false
            implicitHeight: 64
            radius: Appearance.rounding.normal
            color: Appearance.colors.colLayer1
            RowLayout {
                anchors { fill: parent; leftMargin: 16; rightMargin: 14 }
                spacing: 14
                MaterialSymbol {
                    text: "build"
                    iconSize: 24
                    color: Appearance.colors.colPrimary
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 1
                    StyledText {
                        Layout.fillWidth: true
                        text: Translation.tr("Do you have a Liminal OS that does not start?")
                        elide: Text.ElideRight
                        color: Appearance.colors.colOnSurface
                        font.weight: Font.DemiBold
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: Translation.tr("It can be repaired from here without touching your files.")
                        elide: Text.ElideRight
                        color: Appearance.colors.colOnSurfaceVariant
                        font.pixelSize: Appearance.font.pixelSize.smallie
                    }
                }
                ActionButton {
                    buttonText: Translation.tr("Repair a system")
                    onClicked: root.repairAsked()
                }
            }
        }
    }
    Item { Layout.fillHeight: true; Layout.preferredHeight: 1 }
}
