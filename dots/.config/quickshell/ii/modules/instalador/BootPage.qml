pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

RowLayout {
    id: root

    readonly property bool canNext: Setup.bootloader !== ""
    readonly property var about: ({
        "limine": { name: "Limine", text: Translation.tr("Modern and simple. It finds Windows by itself and is the recommended one for Liminal OS.") },
        "systemd-boot": { name: "systemd-boot", text: Translation.tr("The smallest: a plain list that comes with the system. A good choice if Liminal OS is the only one on the computer.") },
        "grub": { name: "GRUB", text: Translation.tr("The best known, with the most options. It starts a little slower than the others.") }
    })
    readonly property var current: root.about[Setup.bootloader] ?? { name: Setup.bootloader, text: "" }

    function focusFirst() {
        list.focusList();
    }

    spacing: 20

    PickList {
        id: list
        Layout.preferredWidth: 210
        Layout.fillHeight: true
        label: Translation.tr("Boot loader")
        options: (Setup.info?.bootloaders ?? []).map(b => ({ key: b, name: root.about[b]?.name ?? b }))
        value: Setup.bootloader
        onChosen: key => Setup.bootloader = key
    }
    ColumnLayout {
        spacing: 14
        PageTitle {
            text: root.current.name
        }
        BootPreview {
            Layout.fillWidth: true
            Layout.fillHeight: true
            kind: Setup.bootloader
        }
        StyledText {
            Layout.fillWidth: true
            // Two lines, so that the preview does not move; below there is something else when Secure Boot can be chosen.
            Layout.preferredHeight: ["off", "setup"].includes(Setup.info?.secureBoot) ? -1 : 42
            text: root.current.text
            color: Appearance.colors.colOnSurfaceVariant
            wrapMode: Text.Wrap
            verticalAlignment: Text.AlignTop
        }
        Check {
            Layout.fillWidth: true
            visible: Setup.info?.canSign ?? false
            text: Translation.tr("Turn on Secure Boot with keys of this computer")
            detail: Translation.tr("Liminal OS is signed and its keys are saved in the board, next to those of Microsoft. From then on, this computer does not start what someone has changed.")
            checked: Setup.secure
            onToggled: Setup.secure = checked
        }
        Hint {
            Layout.fillWidth: true
            text: Setup.info?.secureBoot === "off" ? Translation.tr("Secure Boot is off, and Liminal OS starts like that. To install with it, choose «Setup Mode» in the settings of the board and start the USB again. You can also do it later, in Settings › Firmware.") : ""
        }
    }
}
