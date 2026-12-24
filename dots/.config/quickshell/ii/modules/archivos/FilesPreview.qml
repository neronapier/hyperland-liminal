pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * Side panel with a preview of what is selected, or with the folder if nothing is.
 */
Rectangle {
    id: root
    required property FilesTab tab
    property bool folderToo: true // Without anything selected, the folder
    readonly property var folder: folderToo && tab.isFolder && tab.error === "" && tab.head.name !== undefined
        ? { n: tab.title, u: tab.uri, d: true, k: "folder", s: 0, t: details.info.t ?? 0, m: "inode/directory" } : null
    readonly property var rows: tab.selected.length > 0 ? tab.selected : folder ? [folder] : []
    readonly property var one: rows.length === 1 ? rows[0] : null
    readonly property string kind: one ? (details.info.k ?? one.k) : ""
    readonly property string text: details.more.text ?? ""
    signal openIt(var rows)

    color: Appearance.colors.colLayer1
    radius: Appearance.rounding.normal

    StyledFlickable {
        anchors.fill: parent
        anchors.margins: 16
        contentHeight: column.implicitHeight
        interactive: contentHeight > height
        clip: true

        ColumnLayout {
            id: column
            width: parent.width
            spacing: 14

            Item {
                id: stage
                Layout.fillWidth: true
                implicitHeight: textCard.visible ? 260 : picture.status === Image.Ready ? Math.min(300, width / Math.max(0.5, picture.implicitWidth / Math.max(1, picture.implicitHeight))) : 170

                FileIcon {
                    anchors.centerIn: parent
                    visible: picture.status !== Image.Ready && !textCard.visible && root.rows.length > 0
                    size: 128
                    kind: root.one ? root.kind : "file"
                    name: root.one?.n ?? ""
                    uri: root.one?.u ?? ""
                }
                Rectangle { // How many there are
                    visible: root.rows.length > 1
                    anchors.horizontalCenter: parent.horizontalCenter
                    anchors.horizontalCenterOffset: 44
                    y: parent.height / 2 - 66
                    width: Math.max(32, number.implicitWidth + 18)
                    height: 32
                    radius: 16
                    color: Appearance.colors.colPrimary
                    StyledText {
                        id: number
                        anchors.centerIn: parent
                        text: root.rows.length.toLocaleString(Qt.locale(), "f", 0)
                        font.weight: Font.DemiBold
                        color: Appearance.colors.colOnPrimary
                    }
                }
                Image {
                    id: picture
                    anchors.fill: parent
                    visible: !textCard.visible
                    asynchronous: true
                    cache: false
                    fillMode: Image.PreserveAspectFit
                    source: root.one && ["image", "video", "pdf"].includes(root.kind) ? (details.more.thumb ?? root.one.thumb ?? "") : ""
                }
                Rectangle {
                    id: textCard
                    visible: root.text !== ""
                    anchors.fill: parent
                    radius: Appearance.rounding.small
                    color: Appearance.m3colors.m3surfaceContainerHighest
                    clip: true
                    StyledText {
                        anchors.fill: parent
                        anchors.margins: 12
                        LayoutMirroring.enabled: false
                        horizontalAlignment: undefined // The side is that of what the file says
                        text: root.text
                        textFormat: Text.PlainText
                        wrapMode: Text.WrapAnywhere
                        elide: Text.ElideRight
                        verticalAlignment: Text.AlignTop
                        font.pixelSize: Appearance.font.pixelSize.smaller
                        font.family: root.kind === "code" ? Appearance.font.family.monospace : Appearance.font.family.main
                        color: Appearance.colors.colOnSurface
                    }
                }
                MouseArea {
                    anchors.fill: parent
                    enabled: root.one !== null && !root.one.d
                    onDoubleClicked: root.openIt(root.rows)
                }
            }
            ColumnLayout {
                visible: root.rows.length > 0
                Layout.fillWidth: true
                spacing: 2
                StyledText {
                    Layout.fillWidth: true
                    text: root.one?.n ?? Translation.tr("%1 selected").arg(root.rows.length.toLocaleString(Qt.locale(), "f", 0))
                    textFormat: Text.PlainText
                    wrapMode: Text.WrapAtWordBoundaryOrAnywhere
                    maximumLineCount: 4
                    elide: Text.ElideRight
                    font.pixelSize: Appearance.font.pixelSize.large
                    font.family: Appearance.font.family.title
                    font.variableAxes: Appearance.font.variableAxes.title
                    color: Appearance.colors.colOnSurface
                }
                StyledText {
                    Layout.fillWidth: true
                    visible: text !== ""
                    text: root.one ? details.info.type ?? "" : ""
                    elide: Text.ElideRight
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    color: Appearance.colors.colSubtext
                }
            }
            FilesDetails {
                id: details
                Layout.fillWidth: true
                rows: root.rows.map(r => r === root.folder ? Object.assign({}, r, { t: 0 }) : r)
            }
        }
    }
    StyledText {
        anchors.centerIn: parent
        width: parent.width - 48
        visible: root.rows.length === 0
        horizontalAlignment: Text.AlignHCenter
        wrapMode: Text.Wrap
        text: Translation.tr("Select a file to see it here")
        color: Appearance.colors.colSubtext
    }
}
