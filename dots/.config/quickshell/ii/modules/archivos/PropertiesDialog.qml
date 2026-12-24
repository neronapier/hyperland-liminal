pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * Everything about one or several files, with their permissions.
 */
FilesDialog {
    id: root
    required property var rows
    property var window
    readonly property var one: rows.length === 1 ? rows[0] : null
    readonly property var info: details.info
    readonly property bool folder: one?.d ?? false
    property int mode: 0
    wide: 480

    Connections {
        target: details
        function onInfoChanged() {
            root.mode = details.info.mode ?? 0;
        }
    }

    property bool applied: false // To what is inside

    function setMode(set, clear, inside) {
        FilesEngine.start("chmod", { uris: [root.one.u], set: set, clear: clear, inside: inside }, root.window, r => {
            if (r.state !== "ok") return;
            if (!inside) root.mode = root.mode & ~clear | set;
            root.applied = inside;
        });
    }

    RowLayout {
        spacing: 16
        FileIcon {
            size: 64
            kind: root.one ? (root.info.k ?? root.one.k) : "file"
            name: root.one?.n ?? ""
            uri: root.one?.u ?? ""
        }
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 2
            StyledText {
                Layout.fillWidth: true
                text: root.one?.n ?? FilesEngine.count(root.rows.length)
                textFormat: Text.PlainText
                wrapMode: Text.WrapAtWordBoundaryOrAnywhere
                maximumLineCount: 3
                elide: Text.ElideRight
                font.pixelSize: Appearance.font.pixelSize.larger
                font.family: Appearance.font.family.title
                font.variableAxes: Appearance.font.variableAxes.title
                color: Appearance.colors.colOnSurface
            }
            StyledText {
                visible: text !== ""
                text: root.info.type ?? ""
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
    }
    StyledFlickable {
        Layout.fillWidth: true
        Layout.fillHeight: true
        implicitHeight: contentHeight
        contentHeight: body.implicitHeight
        clip: true
        interactive: contentHeight > height
        ColumnLayout {
            id: body
            width: parent.width
            spacing: 14
            FilesDetails {
                id: details
                Layout.fillWidth: true
                rows: root.rows
                full: true
            }
            Loader {
                Layout.fillWidth: true
                active: root.one !== null && root.info.mode !== undefined
                visible: active
                sourceComponent: ColumnLayout {
                    spacing: 8
                    Rectangle {
                        Layout.fillWidth: true
                        implicitHeight: 1
                        color: Appearance.colors.colOutlineVariant
                    }
                    StyledText {
                        Layout.topMargin: 6
                        text: Translation.tr("Permissions")
                        font.weight: Font.DemiBold
                        color: Appearance.colors.colOnSurface
                    }
                    Repeater {
                        model: [
                            { name: Translation.tr("Owner"), who: root.info.owner, shift: 6 },
                            { name: Translation.tr("Group"), who: root.info.group, shift: 3 },
                            { name: Translation.tr("Others"), who: "", shift: 0 }
                        ]
                        RowLayout {
                            id: line
                            required property var modelData
                            readonly property int bits: root.mode >> modelData.shift & 7
                            Layout.fillWidth: true
                            spacing: 12
                            StyledText {
                                Layout.fillWidth: true
                                text: line.modelData.name + (line.modelData.who ? `  ·  ${line.modelData.who}` : "")
                                textFormat: Text.PlainText
                                elide: Text.ElideRight
                                color: Appearance.colors.colOnSurfaceVariant
                            }
                            StyledComboBox {
                                Layout.fillWidth: false
                                Layout.preferredWidth: 210
                                implicitHeight: 36
                                Accessible.name: line.modelData.name
                                enabled: root.info.mine ?? false
                                opacity: enabled ? 1 : 0.6
                                model: [Translation.tr("No access"), Translation.tr("Only read"), Translation.tr("Read and write")]
                                currentIndex: line.bits & 4 ? (line.bits & 2 ? 2 : 1) : 0
                                onActivated: index => {
                                    const want = [0, 4, 6][index] << line.modelData.shift;
                                    root.setMode(want, (6 << line.modelData.shift) & ~want, false);
                                }
                            }
                        }
                    }
                    RowLayout {
                        visible: !root.folder
                        Layout.fillWidth: true
                        StyledText {
                            Layout.fillWidth: true
                            text: Translation.tr("Can be run as a program")
                            color: Appearance.colors.colOnSurfaceVariant
                        }
                        StyledSwitch {
                            enabled: root.info.mine ?? false
                            checked: (root.mode & 0o111) !== 0
                            Accessible.name: Translation.tr("Can be run as a program")
                            onToggled: {
                                // Only for those who can read it
                                const readers = (root.mode & 0o444) >> 2;
                                root.setMode(checked ? readers : 0, checked ? 0 : 0o111, false);
                            }
                        }
                    }
                    FilesDialogButton {
                        visible: root.folder && (root.info.mine ?? false)
                        Layout.fillWidth: true
                        colBackground: Appearance.colors.colSecondaryContainer
                        colBackgroundHover: Appearance.colors.colSecondaryContainerHover
                        colEnabled: Appearance.colors.colOnSecondaryContainer
                        enabled: !root.applied
                        buttonText: root.applied ? Translation.tr("Applied to everything inside") : Translation.tr("Apply these permissions to everything inside")
                        onClicked: root.setMode(root.mode & 0o666, 0o666 & ~root.mode, true)
                    }
                    StyledText {
                        visible: !(root.info.mine ?? true)
                        Layout.fillWidth: true
                        wrapMode: Text.Wrap
                        text: Translation.tr("Only its owner can change them")
                        font.pixelSize: Appearance.font.pixelSize.smallie
                        color: Appearance.colors.colSubtext
                    }
                }
            }
        }
    }

    buttons: FilesDialogButton {
        main: true
        focus: true
        buttonText: Translation.tr("Close")
        onClicked: root.close()
    }
}
