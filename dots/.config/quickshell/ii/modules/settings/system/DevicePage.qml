pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("About this computer")
    loading: !status.loaded && status.error.length === 0
    errorSource: status
    readonly property var info: status.result ?? ({})
    property bool copied: false

    SystemCommand {
        id: status
        Component.onCompleted: ask(["liminal", "system", "about"])
    }
    SystemCommand { id: report }
    Timer {
        interval: 2500
        running: root.copied
        onTriggered: root.copied = false
    }

    SettingGroup {
        section: "device"
        SettingRow {
            icon: "computer"
            title: Translation.tr("Computer name")
            subtitle: root.info.name ?? ""
            clickable: true
            onClicked: {
                name.text = root.info.name;
                rename.error = "";
                rename.open();
            }
        }
        Repeater {
            model: [
                { icon: "deployed_code", name: Translation.tr("System"), text: root.info.system },
                { icon: "laptop_windows", name: Translation.tr("Model"), text: root.info.model },
                { icon: "memory", name: Translation.tr("Processor"), text: root.info.processor },
                { icon: "memory_alt", name: Translation.tr("Memory"), text: root.info.memory ? `${StringUtils.decimal(root.info.memory / 1073741824)} GB` : "" },
                { icon: "developer_board", name: Translation.tr("Graphics"), text: (root.info.graphics ?? []).join("\n") }
            ].filter(r => r.text)
            SettingRow {
                required property var modelData
                icon: modelData.icon
                title: modelData.name
                subtitle: modelData.text
            }
        }
    }

    SettingGroup {
        title: Translation.tr("Versions")
        Repeater {
            model: [["Liminal", root.info.liminal], ["Hyprland", root.info.hyprland], ["Quickshell", root.info.quickshell], ["Linux", root.info.kernel], [Translation.tr("Startup"), root.info.firmware]].filter(r => r[1])
            SettingRow {
                id: version
                required property var modelData
                title: modelData[0]
                StyledText {
                    text: version.modelData[1]
                    color: Appearance.colors.colOnSurfaceVariant
                }
            }
        }
    }

    SettingGroup {
        SettingRow {
            icon: "content_paste"
            title: Translation.tr("Copy the report")
            subtitle: Translation.tr("To ask for help. It does not carry your name, that of the computer, or addresses")
            SettingButton {
                symbol: root.copied ? "check" : "content_copy"
                buttonText: root.copied ? Translation.tr("Copied") : Translation.tr("Copy")
                onClicked: report.ask(["liminal", "system", "about", "report"], null, text => {
                    Quickshell.clipboardText = text;
                    root.copied = true;
                })
            }
        }
    }

    SettingDialog {
        id: rename
        title: Translation.tr("Computer name")
        description: Translation.tr("The one seen by others on the network and over Bluetooth")
        busy: renaming.busy
        acceptEnabled: name.text.trim().length > 0
        onOpened: name.focusInput()
        onAccepted: renaming.ask(["liminal", "system", "about", "rename", name.text.trim()])
        SystemCommand {
            id: renaming
            onDone: {
                rename.close();
                status.ask(["liminal", "system", "about"]);
            }
            onFailed: error => rename.error = error
        }
        SettingField {
            id: name
            input.maximumLength: 63
            onAccepted: rename.submit()
        }
    }
}
