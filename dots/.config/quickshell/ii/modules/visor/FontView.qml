pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** A typeface: how it looks at several sizes, with the text one wants, and installing it. */
Item {
    id: root
    required property var file
    signal said(string text, bool failed)

    onFileChanged: about.ask(["liminal", "view", "font", "--", root.file.uri])
    Component.onCompleted: about.ask(["liminal", "view", "font", "--", root.file.uri])
    SystemCommand { id: about }
    SystemCommand {
        id: install
        onDone: {
            about.ask(["liminal", "view", "font", "--", root.file.uri]);
            root.said(Translation.tr("Installed. Programs already open will see it when you open them again."), false);
        }
        onFailed: error => root.said(error, true)
    }
    FontLoader {
        id: face
        source: root.file.uri
    }

    StyledFlickable {
        anchors.fill: parent
        contentHeight: column.implicitHeight + 64
        visible: face.status === FontLoader.Ready
        ColumnLayout {
            id: column
            y: 32
            anchors.horizontalCenter: parent.horizontalCenter
            width: Math.min(parent.width - 56, 860)
            spacing: 24
            RowLayout {
                Layout.fillWidth: true
                spacing: 16
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    Text {
                        Layout.fillWidth: true
                        text: about.result?.family ?? face.name
                        textFormat: Text.PlainText
                        font: face.font
                        fontSizeMode: Text.HorizontalFit
                        minimumPixelSize: 20
                        Component.onCompleted: font.pixelSize = 40
                        color: Appearance.colors.colOnSurface
                    }
                    StyledText {
                        text: about.result?.style ?? ""
                        color: Appearance.colors.colOnSurfaceVariant
                    }
                }
                SettingButton {
                    readonly property bool there: about.result?.installed ?? false
                    primary: !there
                    enabled: !there && !install.busy && about.loaded
                    symbol: there ? "check" : ""
                    buttonText: there ? Translation.tr("Font installed") : Translation.tr("Install")
                    onClicked: install.ask(["liminal", "view", "font", "install", "--", root.file.uri])
                }
            }
            SettingField {
                id: sample
                label: Translation.tr("Sample text")
                text: Translation.tr("The quick brown fox jumps over the lazy dog")
            }
            Repeater {
                model: [48, 32, 24, 18, 14]
                RowLayout {
                    id: line
                    required property int modelData
                    Layout.fillWidth: true
                    spacing: 16
                    StyledText {
                        Layout.preferredWidth: 24
                        Layout.alignment: Qt.AlignTop
                        text: line.modelData
                        font.features: ({ "tnum": 1 })
                        font.pixelSize: Appearance.font.pixelSize.smaller
                        color: Appearance.colors.colOnSurfaceVariant
                    }
                    Text {
                        Layout.fillWidth: true
                        text: sample.text
                        textFormat: Text.PlainText
                        wrapMode: Text.WrapAtWordBoundaryOrAnywhere
                        font.family: face.font.family
                        font.weight: face.font.weight
                        font.styleName: face.font.styleName
                        font.pixelSize: line.modelData
                        color: Appearance.colors.colOnSurface
                    }
                }
            }
            Text {
                Layout.fillWidth: true
                text: "ABCDEFGHIJKLMNÑOPQRSTUVWXYZ\nabcdefghijklmnñopqrstuvwxyz\náéíóúü ¿¡!? 0123456789 €$%&@#"
                wrapMode: Text.WrapAnywhere
                lineHeight: 1.3
                font.family: face.font.family
                font.weight: face.font.weight
                font.styleName: face.font.styleName
                font.pixelSize: 22
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
    }
    PagePlaceholder {
        shown: face.status === FontLoader.Error
        icon: "font_download_off"
        title: Translation.tr("This typeface cannot be shown")
        description: about.error
    }
}
