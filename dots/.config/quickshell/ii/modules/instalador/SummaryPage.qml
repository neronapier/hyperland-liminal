pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

ColumnLayout {
    id: root

    readonly property bool canNext: !Setup.planning && Setup.planned !== null
    readonly property string hint: Setup.mode === "" ? Translation.tr("The disk has changed. Go back and choose again what to do with it.") : Setup.planning ? Translation.tr("Checking everything…") : ""
    readonly property var chosen: [
        ...(Setup.nvidia ? [Translation.tr("NVIDIA driver")] : []),
        ...(Setup.games ? [Translation.tr("Games")] : []),
        ...(Setup.info?.packages ?? []).filter(p => Setup.online && Setup.packages.includes(p.key)).map(p => p.name)
    ]

    Component.onCompleted: {
        if (!Setup.online)
            Setup.packages = [];
        Setup.planned = null;
        Setup.replan(true);
    }

    spacing: 12

    StyledText {
        Layout.fillWidth: true
        text: Translation.tr("This is what will be done when you press Install. Until then, nothing changes.")
        color: Appearance.colors.colOnSurfaceVariant
        wrapMode: Text.Wrap
    }
    Hint {
        Layout.fillWidth: true
        kind: "warn"
        text: Setup.planError
        textColor: Appearance.colors.colOnSurface
    }

    Rectangle {
        Layout.fillWidth: true
        Layout.fillHeight: true
        radius: Appearance.rounding.normal
        color: Appearance.colors.colLayer1
        clip: true
        border.width: flick.activeFocus ? 2 : 0
        border.color: Appearance.colors.colPrimary

        Flickable {
            id: flick
            anchors.fill: parent
            anchors.margins: 18
            anchors.rightMargin: 8
            clip: true
            contentHeight: content.implicitHeight
            boundsBehavior: Flickable.StopAtBounds
            activeFocusOnTab: contentHeight > height
            Keys.onDownPressed: contentY = Math.min(contentHeight - height, contentY + 60)
            Keys.onUpPressed: contentY = Math.max(0, contentY - 60)
            ScrollBar.vertical: StyledScrollBar { policy: flick.contentHeight > flick.height ? ScrollBar.AlwaysOn : ScrollBar.AlwaysOff }

            ColumnLayout {
                id: content
                width: flick.width - 18
                spacing: 16

                component Section: RowLayout {
                    id: section
                    property string icon: ""
                    property string title: ""
                    property var lines: []
                    default property alias extra: body.data
                    spacing: 14
                    Layout.fillWidth: true
                    MaterialSymbol {
                        Layout.alignment: Qt.AlignTop
                        text: section.icon
                        iconSize: 22
                        color: Appearance.colors.colPrimary
                    }
                    ColumnLayout {
                        id: body
                        Layout.fillWidth: true
                        spacing: 4
                        StyledText {
                            text: section.title
                            font.weight: Font.DemiBold
                            color: Appearance.colors.colOnSurface
                        }
                        Repeater {
                            model: section.lines
                            StyledText {
                                required property string modelData
                                Layout.fillWidth: true
                                text: modelData
                                color: Appearance.colors.colOnSurfaceVariant
                                wrapMode: Text.Wrap
                            }
                        }
                    }
                }

                Section {
                    icon: "hard_drive"
                    title: Translation.tr("Partitions")
                    lines: [Setup.disk ? ({
                        erase: Translation.tr("Erase %1 and install Liminal OS."),
                        parallel: Translation.tr("Install Liminal OS alongside what is on %1."),
                        replace: Translation.tr("Replace %2, of %1, with Liminal OS."),
                        manual: Translation.tr("Install Liminal OS on %1 with the partitions you have chosen.")
                    })[Setup.mode]?.replace("%1", Setup.diskName(Setup.disk)).replace("%2", Setup.part) ?? "" : ""]
                    DiskBar {
                        Layout.fillWidth: true
                        Layout.topMargin: 8
                        label: Translation.tr("Now:")
                        labelWidth: 72
                        parts: Setup.planned?.before ?? Setup.disk?.parts ?? []
                    }
                    DiskBar {
                        Layout.fillWidth: true
                        Layout.topMargin: 4
                        visible: Setup.planned !== null
                        label: Translation.tr("After:")
                        labelWidth: 72
                        parts: Setup.planned?.after ?? []
                    }
                    Repeater {
                        model: Setup.planned?.steps ?? []
                        RowLayout {
                            id: stepLine
                            required property string modelData
                            spacing: 8
                            StyledText {
                                Layout.alignment: Qt.AlignTop
                                text: "•"
                                color: Appearance.colors.colPrimary
                            }
                            StyledText {
                                Layout.fillWidth: true
                                text: stepLine.modelData
                                textFormat: Text.PlainText // It quotes labels, and one with «<…>» would hide what is erased
                                color: Appearance.colors.colOnSurfaceVariant
                                wrapMode: Text.Wrap
                            }
                        }
                    }
                    Repeater {
                        model: Setup.planned?.warnings ?? []
                        Hint {
                            required property string modelData
                            Layout.fillWidth: true
                            kind: "warn"
                            text: modelData
                        }
                    }
                }
                Section {
                    icon: "public"
                    title: Translation.tr("Location")
                    lines: [
                        Translation.tr("Time zone: %1.").arg(Setup.cityName(Setup.zone)),
                        Translation.tr("The system language will be %1.").arg(Setup.localeName(Setup.locale)),
                        Translation.tr("Numbers and dates will be written as in %1.").arg(Setup.localeName(Setup.formats))
                    ]
                }
                Section {
                    icon: "keyboard"
                    title: Translation.tr("Keyboard")
                    lines: [[Setup.layoutInfo?.name ?? Setup.layout, ...(Setup.variant ? [Setup.layoutInfo?.variants.find(v => v.key === Setup.variant)?.name ?? Setup.variant] : [])].join(" · ")]
                }
                Section {
                    icon: "power_settings_new"
                    title: Translation.tr("Startup")
                    lines: [({ limine: "Limine", grub: "GRUB" })[Setup.bootloader] ?? Setup.bootloader, ...(Setup.secure ? [Translation.tr("Secure Boot with keys of this computer.")] : []), ...(Setup.encrypt ? [Translation.tr("The disk is encrypted, and its password will be asked at startup.")] : [])]
                }
                Section {
                    icon: "apps"
                    title: Translation.tr("Programs")
                    lines: [root.chosen.length ? root.chosen.join(", ") : Translation.tr("Only what is included in Liminal OS.")]
                }
                Section {
                    icon: "person"
                    title: Translation.tr("User")
                    lines: [
                        Setup.fullName.trim() ? `${Setup.fullName.trim()} (${Setup.user})` : Setup.user,
                        Translation.tr("Computer name: %1.").arg(Setup.hostname),
                        ...(Setup.autologin ? [Translation.tr("It logs in without asking for the password.")] : [])
                    ]
                }
            }
        }
    }
}
