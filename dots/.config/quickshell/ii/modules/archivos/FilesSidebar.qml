pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions

/**
 * Places of the user, favorites, disks, phones and servers.
 */
Item {
    id: root
    required property string uri // Where the window is
    property var without: [] // Places that are of no use to this window
    signal go(string uri, bool newTab)
    signal menu(var place, real x, real y)
    signal dropped(var uris, string to, bool ours)
    signal driveAction(string what, var drive)

    readonly property var places: [
        { uri: FilesEngine.home, name: Translation.tr("Home"), icon: "home" },
        ...FilesEngine.userDirs.filter(d => d.key !== "templates").map(d => ({
            uri: d.uri, name: d.name, icon: ({ desktop: "desktop_windows", documents: "description", downloads: "download",
                pictures: "image", music: "music_note", videos: "movie" })[d.key]
        })),
        { uri: "recent:///", name: Translation.tr("Recent"), icon: "schedule" },
        { uri: "trash:///", name: Translation.tr("Trash"), icon: FilesEngine.trashFull ? "delete" : "delete_outline", trash: true }
    ].filter(p => !root.without.includes(p.uri))

    /** The place that best explains where one is. */
    readonly property string active: {
        const all = [...root.places.map(p => p.uri), ...FilesEngine.favorites.map(p => p.uri), ...FilesEngine.drives.map(d => d.uri ?? ""), ...FilesEngine.farPlaces.map(p => p.uri)];
        const far = FilesEngine.isFar(root.uri); // It is not part of the disk of the system, even if its address is
        const fits = u => u !== "" && !(far && !FilesEngine.isFar(u)) && (root.uri === u || root.uri.startsWith(u.endsWith("/") ? u : u + "/"));
        return all.filter(fits).sort((a, b) => b.length - a.length)[0] ?? "";
    }

    function driveName(d) {
        if (d.system) return Translation.tr("System");
        if (d.name) return d.name;
        if (d.locked) return Translation.tr("Encrypted disk, %1").arg(FilesEngine.size(d.size));
        return (d.removable ? Translation.tr("USB drive, %1") : Translation.tr("Disk, %1")).arg(FilesEngine.size(d.size));
    }

    // Those that are already in the list are not repeated, but a Windows or a NAS may have more folders to open
    readonly property var found: FilesEngine.found.filter(f => f.kind === "smb" || !FilesEngine.servers.some(s => s.kind === f.kind && s.host === f.host))

    component Title: StyledText {
        Layout.fillWidth: true
        Layout.leftMargin: 14
        Layout.topMargin: 14
        Layout.bottomMargin: 4
        font.pixelSize: Appearance.font.pixelSize.smaller
        font.weight: Font.DemiBold
        color: Appearance.colors.colSubtext
    }

    component Place: RippleButton {
        id: place
        required property var info
        property string symbol: info.icon ?? "folder"
        property string label: info.name
        property bool isActive: root.active !== "" && root.active === info.uri
        property string detail: ""
        property real used: -1
        property bool missing: info.exists === false
        property Component trailing: null
        property bool dropHere: false

        Layout.fillWidth: true
        implicitHeight: detail !== "" ? 50 : 36
        buttonRadius: Appearance.rounding.small
        pointingHandCursor: false
        focusPolicy: Qt.TabFocus
        Accessible.name: label
        toggled: isActive
        colBackgroundToggled: Appearance.colors.colSecondaryContainer
        colBackgroundToggledHover: Appearance.colors.colSecondaryContainerHover
        colRippleToggled: Appearance.colors.colSecondaryContainerActive
        colBackground: dropHere ? Appearance.colors.colPrimaryContainer : ColorUtils.transparentize(Appearance.colors.colLayer1Hover, 1)
        padding: 0
        readonly property color ink: isActive ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnLayer1
        readonly property color dim: isActive ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colSubtext

        onClicked: info.uri !== "" ? root.go(info.start || info.uri, false) : root.driveAction("open", info)
        middleClickAction: () => {
            if (info.uri !== "") root.go(info.start || info.uri, true);
        }
        altAction: event => {
            const p = mapToItem(root, event.x, event.y);
            root.menu(info, p.x, p.y);
        }
        focusGap: 0

        Rectangle {
            anchors.fill: parent
            visible: place.dropHere
            radius: Appearance.rounding.small
            color: "transparent"
            border.width: 2
            border.color: Appearance.colors.colPrimary
        }

        contentItem: RowLayout {
            spacing: 10
            opacity: place.missing ? 0.5 : 1
            MaterialSymbol {
                Layout.leftMargin: 14
                text: place.symbol
                iconSize: 20
                fill: place.isActive ? 1 : 0
                color: place.ink
            }
            ColumnLayout {
                Layout.fillWidth: true
                Layout.rightMargin: place.trailing ? 0 : 12
                spacing: 3
                StyledText {
                    Layout.fillWidth: true
                    text: place.label
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    font.pixelSize: Appearance.font.pixelSize.small
                    font.family: Appearance.font.family.main
                    color: place.ink
                }
                Rectangle {
                    visible: place.used >= 0
                    Layout.fillWidth: true
                    implicitHeight: 3
                    radius: 2
                    color: ColorUtils.applyAlpha(place.ink, 0.18)
                    Rectangle {
                        width: parent.width * Math.max(0, Math.min(1, place.used))
                        height: parent.height
                        radius: 2
                        color: place.used > 0.93 ? Appearance.colors.colError : Appearance.colors.colPrimary
                    }
                }
                StyledText {
                    visible: place.detail !== ""
                    Layout.fillWidth: true
                    text: place.detail
                    elide: Text.ElideRight
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    font.family: Appearance.font.family.main
                    color: place.dim
                }
            }
            Loader {
                visible: active
                active: place.trailing !== null
                sourceComponent: place.trailing
                Layout.rightMargin: 6
            }
        }

        DropArea {
            anchors.fill: parent
            enabled: place.info.uri.startsWith("file:") || (place.info.trash ?? false)
            keys: ["text/uri-list"]
            onEntered: place.dropHere = true
            onExited: place.dropHere = false
            onDropped: drop => {
                place.dropHere = false;
                const ours = FilesEngine.dragging;
                const uris = ours ? ours.uris : drop.getDataAsString("text/uri-list").split(/\r?\n/).filter(u => u.startsWith("file:"));
                if (ours?.from === place.info.uri || uris.length === 0) {
                    drop.accepted = false;
                    return;
                }
                drop.accept(Qt.CopyAction);
                root.dropped(uris, place.info.uri, ours !== null && drop.proposedAction !== Qt.CopyAction);
            }
        }
    }

    // A phone or a server
    component Far: Place {
        id: far
        required property var modelData
        readonly property bool mounted: (modelData.uri ?? "") !== ""
        readonly property bool connecting: FilesEngine.connecting.includes(modelData.id)
        property string leaveTip: ""
        symbol: FilesEngine.farIcon(info)
        trailing: mounted ? leaveComponent : null
        Component {
            id: leaveComponent
            FilesButton {
                implicitWidth: 30
                implicitHeight: 30
                symbol: "eject"
                iconSize: 18
                tip: far.leaveTip
                onClicked: root.driveAction("leave", far.info)
            }
        }
    }

    StyledFlickable {
        anchors.fill: parent
        contentHeight: column.implicitHeight + 12
        clip: true

        ColumnLayout {
            id: column
            width: parent.width
            spacing: 2

            Repeater {
                model: root.places
                Place {
                    required property var modelData
                    info: modelData
                }
            }

            Title {
                visible: FilesEngine.favorites.length > 0 || addFavorite.visible
                text: Translation.tr("Favorites")
            }
            Repeater {
                model: FilesEngine.favorites
                Place {
                    required property var modelData
                    info: Object.assign({ favorite: true, icon: "folder" }, modelData)
                }
            }
            Rectangle { // Only while a folder is being dragged
                id: addFavorite
                readonly property var dirs: (FilesEngine.dragging?.dirs ?? []).filter(u => !FilesEngine.settings.favorites.includes(u))
                visible: dirs.length > 0
                Layout.fillWidth: true
                implicitHeight: 40
                radius: Appearance.rounding.small
                color: favoriteDrop.containsDrag ? Appearance.colors.colPrimaryContainer : "transparent"
                border.width: 1
                border.color: favoriteDrop.containsDrag ? Appearance.colors.colPrimary : Appearance.colors.colOutline
                RowLayout {
                    anchors.fill: parent
                    anchors.leftMargin: 14
                    anchors.rightMargin: 10
                    spacing: 10
                    MaterialSymbol {
                        text: "star"
                        iconSize: 20
                        color: Appearance.colors.colPrimary
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: Translation.tr("Add to favorites")
                        elide: Text.ElideRight
                        color: Appearance.colors.colOnLayer1
                        font.pixelSize: Appearance.font.pixelSize.smallie
                    }
                }
                DropArea {
                    id: favoriteDrop
                    anchors.fill: parent
                    keys: ["text/uri-list"]
                    onDropped: drop => {
                        drop.accept(Qt.CopyAction);
                        FilesEngine.addFavorites(addFavorite.dirs);
                    }
                }
            }

            Title {
                visible: FilesEngine.drives.length + FilesEngine.phones.length > 0
                text: Translation.tr("Devices")
            }
            Repeater {
                model: FilesEngine.drives
                Place {
                    id: drive
                    required property var modelData
                    readonly property bool mounted: (modelData.uri ?? "") !== ""
                    info: Object.assign({}, modelData, { uri: modelData.uri ?? "", drive: true })
                    label: root.driveName(modelData)
                    symbol: modelData.system ? "computer" : modelData.icon
                    detail: mounted ? Translation.tr("%1 free").arg(FilesEngine.size(modelData.free))
                        : modelData.locked ? Translation.tr("Locked") : Translation.tr("Click to open")
                    used: mounted && modelData.total > 0 ? 1 - modelData.free / modelData.total : -1
                    trailing: mounted && !modelData.system ? ejectComponent : null
                    Component {
                        id: ejectComponent
                        FilesButton {
                            implicitWidth: 30
                            implicitHeight: 30
                            symbol: "eject"
                            iconSize: 18
                            tip: drive.modelData.removable ? Translation.tr("Eject safely") : Translation.tr("Unmount")
                            onClicked: root.driveAction(drive.modelData.removable ? "eject" : "unmount", drive.modelData)
                        }
                    }
                }
            }
            Repeater {
                model: FilesEngine.phones
                Far {
                    info: Object.assign({}, modelData, { uri: modelData.uri ?? "", phone: true })
                    detail: connecting ? Translation.tr("Connecting…") : mounted ? Translation.tr("Phone") : Translation.tr("Click to open")
                    leaveTip: Translation.tr("Eject safely")
                }
            }

            RowLayout {
                Layout.fillWidth: true
                Title { text: Translation.tr("Network") }
                FilesButton {
                    Layout.topMargin: 10
                    Layout.rightMargin: 6
                    implicitWidth: 30
                    implicitHeight: 30
                    iconSize: 18
                    symbol: "refresh"
                    enabled: !FilesEngine.looking
                    opacity: enabled ? 1 : 0.4
                    tip: Translation.tr("Look for computers in the network")
                    onClicked: FilesEngine.discover(true)
                }
            }
            Repeater {
                model: FilesEngine.servers
                Far {
                    info: Object.assign({}, modelData, { uri: modelData.uri ?? "", server: true })
                    detail: connecting ? Translation.tr("Connecting…") : !mounted ? Translation.tr("Not connected")
                        : modelData.host !== modelData.name ? modelData.host : modelData.user
                    leaveTip: Translation.tr("Disconnect")
                }
            }
            Repeater {
                model: root.found
                Far {
                    info: Object.assign({}, modelData, { uri: "", server: true, found: true })
                    detail: connecting ? Translation.tr("Connecting…") : modelData.kind === "sftp" ? Translation.tr("In this network, SFTP") : Translation.tr("In this network")
                }
            }
            Place {
                info: ({ uri: "", name: Translation.tr("Connect to a server…"), icon: "add_link", connect: true })
                altAction: () => {}
            }
        }
    }
}
