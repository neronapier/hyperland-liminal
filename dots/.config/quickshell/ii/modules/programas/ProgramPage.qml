pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import Quickshell
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** Everything about a program, with what can be done with it. */
StyledFlickable {
    id: root
    required property var program
    readonly property var info: command.result ?? root.program
    readonly property bool installed: root.info.installed.length > 0
    readonly property bool working: Programs.busy && (Programs.job.packages ?? []).includes(root.program.package)
    /** `byId` answers nothing until the list is read, and does not say when that happens: the list does. */
    readonly property var entry: root.info.desktop && DesktopEntries.applications.values.length > 0 ? DesktopEntries.byId(root.info.desktop.replace(/\.desktop$/, "")) : null
    readonly property var shots: (root.info.screenshots ?? []).filter(s => !root.broken.includes(s.small))
    property var broken: []

    signal back()
    signal installAsked(var program)
    signal removeAsked(var program)
    /** The same one, from the other place where it is. */
    signal otherAsked(var program)

    readonly property bool flathub: root.program.repo === "flathub"
    /** What its author asks for it to be able to touch, and what it takes up. Only its server knows. */
    readonly property var extra: access.result
    readonly property var folders: ({
        "xdg-desktop": Translation.tr("Desktop"), "xdg-documents": Translation.tr("Documents"), "xdg-download": Translation.tr("Downloads"),
        "xdg-music": Translation.tr("Music"), "xdg-pictures": Translation.tr("Pictures"), "xdg-videos": Translation.tr("Videos")
    })
    readonly property var permissions: (root.extra?.access ?? []).map(a => Object.assign({ which: a.which }, ({
        "escape": { icon: "warning", title: Translation.tr("Everything, without limits"), text: Translation.tr("It can run any program outside its own space, as if it were not isolated.") },
        "files": { icon: "folder_open", title: Translation.tr("All your files"), text: Translation.tr("It can read, change and delete everything in your personal folder and in other disks.") },
        "files-read": { icon: "folder_open", title: Translation.tr("All your files, only to read them"), text: Translation.tr("Those in your personal folder and in other disks.") },
        "home": { icon: "folder_open", title: Translation.tr("Your whole personal folder"), text: Translation.tr("It can read, change and delete everything in it.") },
        "home-read": { icon: "folder_open", title: Translation.tr("Your whole personal folder, only to read it"), text: "" },
        "folders": { icon: "folder", title: Translation.tr("Some folders"), text: [...new Set(a.which.map(f => root.folders[f.split("/")[0]] ?? f))].join(", ") },
        "bus": { icon: "hub", title: Translation.tr("The other programs and the system"), text: Translation.tr("It can give them orders without limits.") },
        "devices": { icon: "usb", title: Translation.tr("The devices"), text: Translation.tr("Camera, controllers, USB drives and the rest of what is connected.") },
        "x11": { icon: "keyboard", title: Translation.tr("What is typed in some programs"), text: Translation.tr("It draws its windows in an older way, which does not keep it apart from others that do the same.") }
    })[a.what] ?? { icon: "help", title: a.what, text: "" }))

    function reload() {
        command.ask(["liminal", "apps", "show", ...Programs.from(root.program), "--id", root.program.id, "--", root.program.package]);
        // `flathub` may still be that of the previous one
        if (Programs.from(root.program).length > 0) access.ask(["liminal", "apps", "access", "--", root.program.package]);
    }
    onProgramChanged: {
        command.result = null;
        access.result = null;
        access.error = "";
        root.broken = [];
        root.contentY = 0;
        root.reload();
    }
    Component.onCompleted: back.forceActiveFocus()
    /** It has been decided not to install it. */
    function installDeclined() {
        installButton.forceActiveFocus(installButton.reached ? Qt.TabFocusReason : Qt.OtherFocusReason);
    }
    Connections {
        target: Programs
        function onChanged() { root.reload(); }
    }
    SystemCommand { id: command }
    SystemCommand { id: access }

    clip: true
    contentHeight: column.implicitHeight + 64

    readonly property Item focused: Window.activeFocusItem
    onFocusedChanged: {
        for (let i = root.focused; i; i = i.parent) {
            if (i !== column) continue;
            const y = root.focused.mapToItem(root.contentItem, 0, 0).y;
            if (y < root.contentY + 12) root.contentY = Math.max(0, y - 28);
            else if (y + root.focused.height > root.contentY + root.height - 12)
                root.contentY = Math.min(root.contentHeight - root.height, y + root.focused.height - root.height + 28);
            return;
        }
    }

    ColumnLayout {
        id: column
        y: 16
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(root.width - 56, 860)
        spacing: 22

        SettingButton {
            id: back
            Layout.leftMargin: -8
            symbol: Translation.rightToLeft ? "arrow_forward" : "arrow_back"
            tip: Translation.tr("Back")
            onClicked: root.back()
        }

        GridLayout {
            Layout.fillWidth: true
            columns: root.width < 620 ? 1 : 2
            columnSpacing: 20
            rowSpacing: 16
            RowLayout {
                Layout.fillWidth: true
                spacing: 20
                ProgramIcon {
                    icon: root.info.icon
                    name: root.info.name
                    program: root.info.id.length > 0
                    size: 88
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 3
                    PageTitle {
                        text: root.info.name
                        wrapMode: Text.Wrap
                        maximumLineCount: 2
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: root.info.summary
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        color: Appearance.colors.colOnSurface
                    }
                    StyledText {
                        Layout.fillWidth: true
                        visible: text.length > 0
                        text: root.info.developer ?? ""
                        textFormat: Text.PlainText
                        font.pixelSize: Appearance.font.pixelSize.smallie
                        color: Appearance.colors.colOnSurfaceVariant
                        elide: Text.ElideRight
                    }
                }
            }
            RowLayout {
                Layout.fillWidth: false
                spacing: 8
                SettingButton {
                    visible: root.installed && !(root.info.vital ?? false)
                    danger: true
                    buttonText: Translation.tr("Remove")
                    enabled: !Programs.busy
                    onClicked: root.removeAsked(root.info)
                }
                SettingButton {
                    visible: root.installed && root.entry !== null
                    primary: true
                    implicitHeight: 40
                    buttonText: Translation.tr("Open")
                    onClicked: root.entry.execute()
                }
                SettingButton {
                    id: installButton
                    property bool reached: false // With the keyboard
                    visible: !root.installed
                    primary: true
                    implicitHeight: 40
                    symbol: root.working ? "" : "download"
                    buttonText: root.working ? Translation.tr("Installing…") : Translation.tr("Install")
                    enabled: !Programs.busy
                    // Its own card is read-only: the keyboard never gets to it
                    Accessible.description: !root.flathub ? "" : [
                        root.info.verified === undefined ? "" : root.info.verified ? Translation.tr("Published by its author") : Translation.tr("Author not verified"),
                        root.extra === null ? "" : `${Translation.tr("What it can access")}: ${root.permissions.map(p => p.title).join(", ") || Translation.tr("Nothing else of yours")}`
                    ].filter(t => t.length > 0).join(". ")
                    onClicked: {
                        installButton.reached = installButton.visualFocus;
                        root.forceActiveFocus(); // The button is turned off, and the keyboard would jump to the next thing
                        root.installAsked(root.info);
                    }
                }
            }
        }

        StyledText {
            visible: root.info.vital ?? false
            Layout.fillWidth: true
            text: Translation.tr("It is part of the system and cannot be removed.")
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
        }

        SettingGroup {
            visible: NvidiaCard.available && root.installed && root.entry !== null
            title: Translation.tr("Graphics card")
            SettingSwitch {
                icon: "memory"
                title: Translation.tr("Always use the NVIDIA card")
                subtitle: NvidiaCard.error || Translation.tr("Better for games and 3D. It uses more battery.")
                checked: NvidiaCard.always(root.entry?.id ?? "")
                busy: NvidiaCard.busy
                onChanged: on => NvidiaCard.set(root.entry.id, on)
            }
            SettingRow {
                visible: !NvidiaCard.always(root.entry?.id ?? "")
                icon: "open_in_new"
                title: Translation.tr("Open with the NVIDIA card")
                subtitle: Translation.tr("Only this time")
                SettingButton {
                    buttonText: Translation.tr("Open")
                    Accessible.name: Translation.tr("Open with the NVIDIA card")
                    onClicked: NvidiaCard.open(root.entry.id)
                }
            }
        }

        // The facts that decide whether to install it
        Rectangle {
            Layout.fillWidth: true
            implicitHeight: facts.implicitHeight + 32
            radius: Appearance.rounding.normal
            color: Appearance.colors.colSurfaceContainerHigh
            GridLayout {
                id: facts
                anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; margins: 20 }
                columns: root.width < 620 ? 2 : 5
                uniformCellWidths: true
                columnSpacing: 16
                rowSpacing: 14
                Repeater {
                    model: [
                        { name: Translation.tr("To download"), value: root.flathub ? (root.extra?.download > 0 ? Programs.size(root.extra.download) : access.busy ? "…" : "") : Programs.size(root.info.download) },
                        { name: Translation.tr("On disk"), value: root.flathub ? (root.extra ? Programs.size(root.extra.size) : access.busy ? "…" : "") : Programs.size(root.info.size) },
                        { name: Translation.tr("Version"), value: (root.info.version || root.info.installed).replace(/^\d+:/, "").replace(/-[\d.]+$/, "") },
                        { name: Translation.tr("License"), value: (root.info.license ?? "").startsWith("LicenseRef-proprietary") ? Translation.tr("Proprietary") : root.info.license ?? "" },
                        { name: Translation.tr("Source"), value: root.flathub ? "Flathub" : root.info.repo === "liminal" ? "Liminal OS" : "Arch Linux" }
                    ].filter(f => f.value.length > 0)
                    ColumnLayout {
                        id: fact
                        required property var modelData
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignTop
                        spacing: 1
                        StyledText {
                            text: fact.modelData.name
                            font.pixelSize: Appearance.font.pixelSize.smallie
                            color: Appearance.colors.colOnSurfaceVariant
                        }
                        StyledText {
                            Layout.fillWidth: true
                            text: fact.modelData.value
                            textFormat: Text.PlainText
                            font.weight: Font.Medium
                            color: Appearance.colors.colOnSurface
                            elide: Text.ElideRight
                        }
                    }
                }
            }
        }

        StyledText {
            visible: root.flathub && !root.installed && (root.extra?.shared ?? 0) > 0
            Layout.fillWidth: true
            Layout.maximumWidth: 720
            Layout.topMargin: -10
            text: Translation.tr("Besides, at least %1 of parts that programs from Flathub share, only the first time.").replace("%1", Programs.size(root.extra?.shared ?? 0))
            wrapMode: Text.Wrap
            font.pixelSize: Appearance.font.pixelSize.smallie
            color: Appearance.colors.colOnSurfaceVariant
        }

        SettingGroup {
            id: sources
            visible: !!root.info.other
            title: Translation.tr("Where to get it from")
            Repeater {
                model: !root.info.other ? [] : [{ flathub: false }, { flathub: true }]
                SettingRow {
                    id: place
                    required property var modelData
                    readonly property bool chosen: place.modelData.flathub === root.flathub
                    readonly property bool there: ((place.chosen ? root.info : root.info.other)?.installed ?? "").length > 0
                    clickable: !place.chosen
                    arrowSpace: false
                    icon: place.chosen ? "radio_button_checked" : "radio_button_unchecked"
                    title: (place.modelData.flathub ? "Flathub" : Translation.tr("Arch Linux (recommended)")) + (place.there ? ` · ${Translation.tr("Installed")}` : "")
                    subtitle: place.modelData.flathub ? Translation.tr("It comes with everything it needs and runs apart from the system. It takes up more.")
                        : Translation.tr("It takes up less and is updated with the system.")
                    Accessible.role: Accessible.RadioButton
                    Accessible.checked: place.chosen
                    onClicked: root.otherAsked(root.info.other)
                }
            }
        }

        SettingGroup {
            visible: root.flathub
            title: Translation.tr("What it can access")
            description: Translation.tr("The files that you choose in its windows can always be opened.")
            SettingRow {
                visible: root.info.verified !== undefined
                icon: root.info.verified ? "verified" : "help"
                title: root.info.verified ? Translation.tr("Published by its author") : Translation.tr("Author not verified")
                subtitle: root.info.verified ? ((root.info.by ?? "").length > 0 ? Translation.tr("Flathub has checked it with %1.").replace("%1", root.info.by) : Translation.tr("Flathub has checked it."))
                    : Translation.tr("Flathub has not checked who publishes it. It may be someone other than its author.")
            }
            Repeater {
                model: root.permissions
                SettingRow {
                    required property var modelData
                    icon: modelData.icon
                    title: modelData.title
                    subtitle: modelData.text
                }
            }
            SettingRow {
                visible: root.extra !== null && root.permissions.length === 0
                icon: "shield"
                title: Translation.tr("Nothing else of yours")
                subtitle: Translation.tr("It does not ask for access to your folders or your devices.")
            }
            SettingRow {
                visible: root.extra === null
                icon: access.error.length > 0 ? "wifi_off" : "hourglass_empty"
                title: access.error.length > 0 ? Translation.tr("Its permissions could not be read") : Translation.tr("Reading its permissions…")
                subtitle: access.error
                SettingButton {
                    visible: access.error.length > 0
                    buttonText: Translation.tr("Try again")
                    onClicked: root.reload()
                }
            }
        }

        ListView {
            id: gallery
            visible: root.shots.length > 0
            Layout.fillWidth: true
            implicitHeight: Math.min(300, root.height * 0.5)
            orientation: ListView.Horizontal
            spacing: 12
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: root.shots
            keyNavigationEnabled: true
            activeFocusOnTab: true
            highlightMoveDuration: 0
            Keys.onReturnPressed: viewer.show(gallery.currentIndex)
            Keys.onEnterPressed: viewer.show(gallery.currentIndex)
            Keys.onSpacePressed: viewer.show(gallery.currentIndex)
            Accessible.role: Accessible.Button
            Accessible.name: `${Translation.tr("Screenshots")} ${gallery.currentIndex + 1}/${gallery.count}`
            // Orca says nothing when the keyboard gets to a list like this one
            function say() {
                if (gallery.activeFocus) gallery.Accessible.announce(gallery.Accessible.name, Accessible.Assertive);
            }
            onActiveFocusChanged: gallery.say()
            onCurrentIndexChanged: Qt.callLater(gallery.say)
            delegate: Rectangle {
                id: shot
                required property var modelData
                required property int index
                height: gallery.height
                // The place is reserved, so nothing moves when it arrives.
                width: Math.min(gallery.width, height * (modelData.height > 0 ? modelData.width / modelData.height : image.status === Image.Ready ? image.implicitWidth / image.implicitHeight : 16 / 9))
                radius: Appearance.rounding.normal
                color: Appearance.colors.colSurfaceContainerHigh
                clip: true
                MaterialSymbol {
                    anchors.centerIn: parent
                    visible: image.status !== Image.Ready
                    text: "image"
                    iconSize: 36
                    color: Appearance.colors.colOnSurfaceVariant
                }
                Image {
                    id: image
                    anchors.fill: parent
                    asynchronous: true
                    source: shot.modelData.small
                    sourceSize.height: 600
                    fillMode: Image.PreserveAspectFit
                    opacity: status === Image.Ready ? 1 : 0
                    Behavior on opacity {
                        NumberAnimation { duration: Appearance.timed(180); easing.type: Easing.OutCubic }
                    }
                    onStatusChanged: if (status === Image.Error) root.broken = [...root.broken, shot.modelData.small]
                }
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        gallery.currentIndex = shot.index;
                        viewer.show(shot.index);
                    }
                }
                FocusRing {
                    target: gallery
                    visible: gallery.activeFocus && shot.ListView.isCurrentItem
                    anchors.margins: 0
                    radius: shot.radius
                }
            }
        }

        ColumnLayout {
            visible: (root.info.description ?? []).length > 0
            Layout.fillWidth: true
            Layout.maximumWidth: 720
            spacing: 10
            Repeater {
                model: root.info.description ?? []
                StyledText {
                    required property string modelData
                    Layout.fillWidth: true
                    text: modelData
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    lineHeight: 1.25
                    color: Appearance.colors.colOnSurface
                }
            }
        }

        StyledText {
            visible: (root.info.with ?? []).length > 0
            Layout.fillWidth: true
            Layout.maximumWidth: 720
            text: Translation.tr("It also includes: %1").replace("%1", (root.info.with ?? []).join(", "))
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
        }

        SettingButton {
            visible: (root.info.homepage ?? "").length > 0
            symbol: "open_in_new"
            buttonText: Translation.tr("Website")
            onClicked: StringUtils.openWebLink(root.info.homepage)
        }
    }

    Popup {
        id: viewer
        property int index: 0
        function show(i: int) {
            viewer.index = i;
            viewer.open();
        }
        function step(by: int) {
            viewer.index = Math.max(0, Math.min(root.shots.length - 1, viewer.index + by));
        }
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: parent?.width ?? 0
        height: parent?.height ?? 0
        padding: 0
        modal: true
        focus: true
        closePolicy: Popup.CloseOnEscape
        Overlay.modal: Rectangle { color: Appearance.m3colors.m3scrim; opacity: 0.8 }
        background: Item {}
        enter: Transition {
            NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Appearance.timed(140); easing.type: Easing.OutCubic }
        }
        exit: Transition {
            NumberAnimation { property: "opacity"; to: 0; duration: Appearance.timed(100); easing.type: Easing.OutCubic }
        }
        contentItem: FocusScope {
            focus: true
            Keys.onLeftPressed: viewer.step(Translation.rightToLeft ? 1 : -1)
            Keys.onRightPressed: viewer.step(Translation.rightToLeft ? -1 : 1)
            MouseArea {
                anchors.fill: parent
                onClicked: viewer.close()
            }
            Image {
                anchors.fill: parent
                anchors.margins: 64
                asynchronous: true
                retainWhileLoading: true
                source: viewer.visible ? root.shots[viewer.index]?.large ?? "" : ""
                fillMode: Image.PreserveAspectFit
                mipmap: true
            }
            ViewerButton {
                visible: viewer.index > 0
                anchors { left: parent.left; verticalCenter: parent.verticalCenter }
                symbol: Translation.rightToLeft ? "chevron_right" : "chevron_left"
                tip: Translation.tr("Previous")
                onClicked: viewer.step(-1)
            }
            ViewerButton {
                visible: viewer.index < root.shots.length - 1
                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                symbol: Translation.rightToLeft ? "chevron_left" : "chevron_right"
                tip: Translation.tr("Next")
                onClicked: viewer.step(1)
            }
            ViewerButton {
                anchors { right: parent.right; top: parent.top }
                symbol: "close"
                tip: Translation.tr("Close")
                onClicked: viewer.close()
            }
        }
    }

    component ViewerButton: SettingButton {
        anchors.margins: 12
        implicitWidth: 40
        implicitHeight: 40
        colBackground: Appearance.colors.colSurfaceContainerHigh
    }
}
