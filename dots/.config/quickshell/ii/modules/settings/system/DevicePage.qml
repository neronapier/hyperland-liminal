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
    property string savedReport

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
        id: kernelGroup
        section: "kernel"
        readonly property var kernel: kernelStatus.result ?? null
        visible: kernel?.supported ?? false
        title: Translation.tr("System kernel")
        SettingRow {
            icon: "shield_with_heart"
            title: Translation.tr("Long-term support kernel (LTS)")
            subtitle: {
                const k = kernelGroup.kernel;
                if (!k?.lts) return Translation.tr("An older and calmer Linux, for when something of this computer stops working with the usual one. It is added to the boot menu, and the usual one goes on starting by itself.");
                return k.using ? Translation.tr("Version %1, in use now. To remove it, restart first with the usual one.").arg(k.version)
                    : Translation.tr("Version %1. To use it, restart and choose “%2” in the boot menu.").arg(k.version).arg(Translation.tr("Liminal OS (LTS kernel)"));
            }
            SettingButton {
                visible: kernelGroup.kernel?.lts ?? false
                enabled: !kernelGroup.kernel?.using && !kernelJob.busy
                danger: true
                buttonText: Translation.tr("Remove")
                onClicked: removingKernel.open()
            }
            SettingButton {
                visible: !(kernelGroup.kernel?.lts ?? true)
                enabled: !kernelJob.busy
                buttonText: Translation.tr("Install")
                onClicked: kernelJob.install(kernelGroup.kernel.add, false)
            }
        }
        PackageProgress { job: kernelJob }
    }
    PackageJob {
        id: kernelJob
        onExited: kernelStatus.ask(["liminal", "system", "kernel"])
    }
    SystemCommand {
        id: kernelStatus
        Component.onCompleted: ask(["liminal", "system", "kernel"])
    }
    SettingDialog {
        id: removingKernel
        title: Translation.tr("Remove the LTS kernel?")
        description: Translation.tr("It will no longer be in the boot menu. The usual one stays, and you can install it again whenever you want.")
        acceptText: Translation.tr("Remove")
        danger: true
        onAccepted: {
            kernelJob.remove(kernelGroup.kernel.remove);
            removingKernel.close();
        }
    }

    SettingGroup {
        section: "report"
        title: Translation.tr("Ask for help")
        SettingRow {
            icon: "fact_check"
            title: Translation.tr("Check this computer")
            subtitle: Translation.tr("Looks at whether everything works, one part at a time, and tells you what to do")
            clickable: true
            onClicked: Quickshell.execDetached(["liminal", "settings", "check"])
        }
        SettingRow {
            icon: "bug_report"
            title: Translation.tr("Error report")
            subtitle: Translation.tr("Failed services, programs that crashed and recent warnings. You see it before saving it, and it is not sent anywhere")
            SettingButton {
                buttonText: Translation.tr("Create…")
                onClicked: errors.start()
            }
        }
        SettingNotice {
            Layout.margins: 8
            icon: "check_circle"
            text: root.savedReport.length > 0 ? Translation.tr("Saved in %1").arg(root.savedReport) : ""
            SettingButton {
                buttonText: Translation.tr("Show in folder")
                onClicked: Quickshell.execDetached(["liminal", "files", "open", "--select", "--", root.savedReport])
            }
            SettingButton {
                symbol: "close"
                tip: Translation.tr("Close")
                colText: Appearance.colors.colOnSecondaryContainer
                onClicked: root.savedReport = ""
            }
        }
        SettingRow {
            icon: "content_paste"
            title: Translation.tr("Copy the summary")
            subtitle: Translation.tr("Only the computer and its versions. It does not carry your name, that of the computer, or addresses")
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

    ErrorReportDialog {
        id: errors
        onSaved: path => root.savedReport = path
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
            input.Accessible.name: rename.title
            input.maximumLength: 63
            onAccepted: rename.submit()
        }
    }
}
