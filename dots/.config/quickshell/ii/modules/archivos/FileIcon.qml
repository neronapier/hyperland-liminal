import QtQuick
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions

/**
 * Drawing of a file or a folder, with the colors of the theme.
 */
Item {
    id: root
    property string kind: "file"
    property string name: ""
    property string uri: ""
    property string badge: ""
    property real size: 48

    readonly property bool isFolder: kind === "folder"
    readonly property bool isSmall: size < 40
    readonly property string special: isFolder ? (FilesEngine.userDirs.find(d => d.uri === uri)?.key ?? (uri !== "" && uri === FilesEngine.home ? "home" : "")) : ""
    readonly property var symbols: ({
        image: "image", video: "movie", audio: "music_note", font: "match_case", mail: "mail", pdf: "picture_as_pdf", book: "menu_book",
        sheet: "table_chart", slides: "slideshow", doc: "article", disk: "album", archive: "folder_zip", app: "apps", exec: "terminal",
        package: "deployed_code", key: "key", database: "database", torrent: "download", text: "notes", code: "code", file: "draft",
        desktop: "desktop_windows", documents: "description", downloads: "download", pictures: "image", music: "music_note",
        videos: "movie", templates: "draft", home: "home"
    })
    readonly property color base: Appearance.colors.colPrimary
    readonly property color paper: Appearance.m3colors.m3background

    implicitWidth: size
    implicitHeight: size

    Item { // Folder
        visible: root.isFolder
        anchors.centerIn: parent
        width: root.size * 0.92
        height: root.size * 0.74

        Rectangle {
            width: parent.width * 0.46
            height: parent.height * 0.4
            radius: root.size * 0.08
            color: ColorUtils.mix(root.base, root.paper, 0.58)
        }
        Rectangle {
            y: parent.height * 0.13
            width: parent.width
            height: parent.height * 0.6
            radius: root.size * 0.08
            color: ColorUtils.mix(root.base, root.paper, 0.58)
        }
        Rectangle {
            y: parent.height * 0.25
            width: parent.width
            height: parent.height * 0.75
            radius: root.size * 0.09
            color: ColorUtils.mix(root.base, root.paper, 0.82)
        }
        Loader {
            active: root.special !== ""
            anchors.centerIn: parent
            anchors.verticalCenterOffset: parent.height * 0.125
            sourceComponent: MaterialSymbol {
                text: root.symbols[root.special] ?? ""
                iconSize: Math.round(root.size * 0.36)
                fill: 1
                color: ColorUtils.mix(Appearance.colors.colOnPrimary, root.base, 0.8)
            }
        }
    }

    Rectangle { // Sheet
        visible: !root.isFolder
        anchors.centerIn: parent
        width: root.size * (root.isSmall ? 0.78 : 0.7)
        height: root.size * 0.88
        radius: root.size * 0.09
        color: Appearance.m3colors.m3surfaceContainerHighest
        border.width: 1
        border.color: ColorUtils.mix(Appearance.colors.colOutlineVariant, color, 0.8)

        MaterialSymbol {
            anchors.centerIn: parent
            anchors.verticalCenterOffset: extension.visible ? -root.size * 0.09 : 0
            text: root.symbols[root.kind] ?? "draft"
            iconSize: Math.round(root.size * (root.isSmall ? 0.56 : 0.38))
            fill: 1
            color: root.base
        }
        StyledText {
            id: extension
            readonly property int dot: root.name.lastIndexOf(".")
            visible: root.size >= 64 && dot > 0 && root.name.length - dot <= 6
            anchors.horizontalCenter: parent.horizontalCenter
            anchors.bottom: parent.bottom
            anchors.bottomMargin: root.size * 0.09
            text: visible ? root.name.slice(dot + 1).toUpperCase() : ""
            font.pixelSize: Math.max(9, Math.round(root.size * 0.12))
            font.weight: Font.DemiBold
            color: Appearance.colors.colOnSurfaceVariant
        }
    }

    Rectangle { // Link, broken link…
        visible: root.badge !== ""
        anchors.right: parent.right
        anchors.bottom: parent.bottom
        width: Math.max(14, root.size * 0.3)
        height: width
        radius: width / 2
        color: root.badge === "link_off" ? Appearance.colors.colErrorContainer : Appearance.colors.colSecondaryContainer
        border.width: root.isSmall ? 0 : 2
        border.color: Appearance.colors.colLayer1Base
        MaterialSymbol {
            anchors.centerIn: parent
            text: root.badge
            iconSize: Math.round(parent.width * 0.68)
            color: root.badge === "link_off" ? Appearance.colors.colOnErrorContainer : Appearance.colors.colOnSecondaryContainer
        }
    }
}
