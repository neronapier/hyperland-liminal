import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Widgets
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

SettingPage {
    id: root
    title: Translation.tr("About Umbra")

    component Link: SettingRow {
        id: link
        property string address
        visible: link.address.length > 0
        clickable: true
        onClicked: Qt.openUrlExternally(link.address)
    }
    component Head: RowLayout {
        id: head
        property string name
        property string about
        property alias logo: logoPlace.data
        Layout.margins: 16
        spacing: 18
        Item {
            id: logoPlace
            implicitWidth: 56
            implicitHeight: 56
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2
            StyledText {
                Layout.fillWidth: true
                text: head.name
                font.family: Appearance.font.family.title
                font.pixelSize: Appearance.font.pixelSize.title
                font.variableAxes: Appearance.font.variableAxes.title
                color: Appearance.colors.colOnLayer1
                wrapMode: Text.Wrap
            }
            StyledText {
                Layout.fillWidth: true
                text: head.about
                color: Appearance.colors.colOnSurfaceVariant
                wrapMode: Text.Wrap
            }
        }
    }

    SettingGroup {
        section: "umbra"
        Head {
            name: "Umbra"
            about: Translation.tr("The desktop: the bar, the panels and these windows")
            logo: CustomIcon {
                anchors.fill: parent
                source: "umbra-symbolic"
                colorize: true
                color: Appearance.colors.colPrimary
            }
        }
        Link {
            icon: "language"
            title: Translation.tr("Website")
            subtitle: "liminal.mi-aula.com"
            address: "https://liminal.mi-aula.com"
        }
        Link {
            icon: "auto_stories"
            title: Translation.tr("Guide")
            address: "https://liminal.mi-aula.com/guia.html"
        }
        Link {
            icon: "adjust"
            title: Translation.tr("Issues")
            address: "https://github.com/neronapier/hyperland-liminal/issues"
        }
    }

    SettingGroup {
        section: "system"
        title: Translation.tr("System")
        Head {
            name: SystemInfo.distroName
            about: Translation.tr("What is below: the kernel, the programs and their updates")
            logo: IconImage {
                anchors.fill: parent
                source: Quickshell.iconPath(SystemInfo.logo, true)
            }
        }
        Link {
            icon: "language"
            title: Translation.tr("Website of the system")
            subtitle: address.replace(/^https?:\/\/|\/$/g, "")
            address: SystemInfo.homeUrl
        }
        Link {
            icon: "auto_stories"
            title: Translation.tr("Documentation")
            address: SystemInfo.documentationUrl
        }
        Link {
            icon: "support"
            title: Translation.tr("Help & Support")
            address: SystemInfo.supportUrl
        }
        Link {
            icon: "bug_report"
            title: Translation.tr("Report a Bug")
            address: SystemInfo.bugReportUrl
        }
        Link {
            icon: "policy"
            title: Translation.tr("Privacy Policy")
            address: SystemInfo.privacyPolicyUrl
        }
    }

    SettingGroup {
        section: "credits"
        title: Translation.tr("Credits")
        StyledText {
            Layout.fillWidth: true
            Layout.margins: 16
            Layout.bottomMargin: 8
            wrapMode: Text.Wrap
            textFormat: Text.PlainText
            color: Appearance.colors.colOnLayer1
            text: Translation.tr("Umbra is a modified version of %1, by end-4, who did most of the work. Both are free software under the GPL-3.0 license.").arg("illogical-impulse")
        }
        Link {
            icon: "forum"
            title: Translation.tr("Original project")
            subtitle: "github.com/end-4/dots-hyprland"
            address: "https://github.com/end-4/dots-hyprland"
        }
        Link {
            icon: "volunteer_activism"
            title: Translation.tr("Donate to end-4")
            address: "https://github.com/sponsors/end-4"
        }
    }
}
