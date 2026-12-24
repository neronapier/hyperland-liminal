pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import QtQuick.Window
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.modules.archivos
import qs.modules.herramientas
import qs.modules.settings.system
import qs.services

/** Goes through the pictures of a folder, or its typefaces. */
ToolWindow {
    id: root
    property var files: []
    property int index: 0
    property string kind: "image"
    readonly property var file: root.files[root.index] ?? null
    readonly property bool isFont: root.kind === "font"
    readonly property bool several: root.files.length > 1
    readonly property bool full: root.visibility === Window.FullScreen
    readonly property bool narrow: root.width < 620
    property bool details: false

    toastMargin: picture.changed ? 80 : 24 // Above the buttons that save
    title: root.file ? `${root.file.name} - ${Translation.tr("Images")}` : Translation.tr("Images")
    heading: root.file?.name ?? Translation.tr("Images")
    subheading: root.several ? Translation.tr("%1 of %2").arg(root.index + 1).arg(root.files.length) : ""
    barShown: !root.full
    width: 1000
    height: 700
    minimumWidth: 420
    minimumHeight: 320

    function size(bytes: real): string {
        return StringUtils.size(bytes);
    }

    // ---- which one is seen

    SystemCommand {
        id: lister
        onDone: r => {
            root.kind = r.kind;
            root.files = r.files;
            root.index = r.index;
        }
    }
    function load(uris: var) {
        lister.ask(["liminal", "view", "list", "--", ...uris]);
    }
    Component.onCompleted: root.load(root.place.files ?? [])

    /** Asks before losing changes, and then goes on. */
    function calmly(then: var) {
        if (!picture.changed) {
            then();
            return;
        }
        const d = askComponent.createObject(root, {
            title: Translation.tr("Save the changes?"), text: Translation.tr("You have changed “%1”.").arg(root.file.name),
            action: Translation.tr("Save"), other: Translation.tr("Don't save")
        });
        d.accepted.connect(() => root.save(false, then));
        d.otherChosen.connect(() => {
            picture.restore();
            then();
        });
        root.question = d;
        d.open();
    }
    function go(to: int) {
        if (!root.several || picture.cropping) return;
        const n = root.files.length;
        root.calmly(() => root.index = (to + n) % n);
    }
    property var question: null
    property bool leaving: false
    function leave(): bool {
        if (!picture.changed || root.leaving) return true;
        root.calmly(() => {
            root.leaving = true;
            root.close();
        });
        return false;
    }
    Component {
        id: askComponent
        AskDialog {}
    }

    // ---- what is done with it

    SystemCommand {
        id: work
        onFailed: error => root.toast.show(root.sentence(error), true)
    }
    readonly property bool editable: !root.isFont && picture.ready && /\.(png|jpe?g|webp|avif|hei[cf]|bmp|tiff)$/i.test(root.file?.name ?? "") && !picture.moves

    function save(copy: bool, then: var) {
        if (!picture.changed || work.busy) return;
        const c = picture.crop;
        const args = ["liminal", "view", "save", "--rotate", `${picture.turn}`];
        if (picture.mirrored) args.push("--mirror");
        if (c) args.push("--crop", `${c.x},${c.y},${c.w},${c.h}`);
        if (copy) args.push("--copy");
        work.ask([...args, "--", root.file.uri], "", uri => {
            picture.restore();
            if (copy) root.load([uri]);
            else picture.reload();
            root.toast.show(copy ? Translation.tr("Saved as “%1”").arg(decodeURIComponent(uri.split("/").pop())) : Translation.tr("Saved"));
            then?.();
        });
    }
    function trash() {
        if (!root.file || work.busy || picture.cropping) return;
        const gone = root.file;
        work.ask(["liminal", "view", "trash", "--", gone.uri], "", () => {
            picture.restore();
            const left = root.files.filter(f => f !== gone);
            root.index = Math.min(root.index, Math.max(0, left.length - 1));
            root.files = left;
            root.toast.show(Translation.tr("“%1” is in the trash").arg(gone.name));
        });
    }
    function copy() {
        if (root.file) work.ask(["liminal", "view", "copy", "--", root.file.uri], "", () => root.toast.show(Translation.tr("Copied")));
    }
    function showInFolder() {
        if (root.file) work.ask(["liminal", "files", "open", "--select", "--", root.file.path]);
    }
    function setWallpaper() {
        work.ask(["liminal", "wallpaper", root.file.path], "", () => root.toast.show(Translation.tr("It is now the wallpaper")));
    }
    function toggleFull() {
        if (root.full) root.showNormal();
        else root.showFullScreen();
    }

    Shortcut { sequences: [Mirror.forward, "PgDown"]; enabled: !picture.cropping && !dialogOpen.active; onActivated: root.go(root.index + 1) }
    Shortcut { sequence: "Space"; enabled: !picture.cropping && !dialogOpen.active && !root.onButton; onActivated: root.go(root.index + 1) }
    Shortcut { sequences: [Mirror.back, "Backspace", "PgUp"]; enabled: !picture.cropping && !dialogOpen.active; onActivated: root.go(root.index - 1) }
    Shortcut { sequence: "Home"; enabled: !picture.cropping && !dialogOpen.active; onActivated: root.go(0) }
    Shortcut { sequence: "End"; enabled: !picture.cropping && !dialogOpen.active; onActivated: root.go(root.files.length - 1) }
    Shortcut { sequences: ["+", "=", "Ctrl++", "Ctrl+="]; enabled: !root.isFont; onActivated: picture.zoomBy(1.25) }
    Shortcut { sequences: ["-", "Ctrl+-"]; enabled: !root.isFont; onActivated: picture.zoomBy(0.8) }
    Shortcut { sequences: ["0", "Ctrl+0"]; enabled: !root.isFont; onActivated: picture.fit() }
    Shortcut { sequence: "1"; enabled: !root.isFont; onActivated: picture.actual() }
    Shortcut { sequences: ["R", "Ctrl+R"]; enabled: root.editable && !picture.cropping; onActivated: picture.rotate(90) }
    Shortcut { sequences: ["Shift+R", "Ctrl+Shift+R"]; enabled: root.editable && !picture.cropping; onActivated: picture.rotate(270) }
    Shortcut { sequence: "C"; enabled: root.editable && !picture.cropping; onActivated: picture.startCrop() }
    Shortcut { sequence: "I"; enabled: !root.isFont; onActivated: root.details = !root.details }
    Shortcut { sequences: ["F", "F11"]; onActivated: root.toggleFull() }
    Shortcut { sequence: "Delete"; enabled: !dialogOpen.active; onActivated: root.trash() }
    Shortcut { sequence: "Ctrl+C"; enabled: !root.isFont; onActivated: root.copy() }
    Shortcut { sequence: "Ctrl+S"; onActivated: root.save(false) }
    Shortcut { sequence: "Ctrl+Shift+S"; onActivated: root.save(true) }
    Shortcut { sequence: "Ctrl+O"; onActivated: opener.open() }
    Shortcut {
        sequence: "Escape"
        enabled: !dialogOpen.active
        onActivated: picture.cropping ? picture.cropping = false : root.full ? root.toggleFull() : root.details ? root.details = false : root.close()
    }
    QtObject {
        id: dialogOpen
        readonly property bool active: menu.opened || (root.question?.opened ?? false)
    }

    actions: [
        SettingButton { visible: root.editable && !root.narrow; enabled: !picture.cropping; symbol: "rotate_left"; tip: Translation.tr("Rotate left"); onClicked: picture.rotate(270) },
        SettingButton { visible: root.editable; enabled: !picture.cropping; symbol: "rotate_right"; tip: Translation.tr("Rotate right"); onClicked: picture.rotate(90) },
        SettingButton { visible: root.editable; enabled: !picture.cropping; symbol: "crop"; tip: Translation.tr("Crop"); onClicked: picture.startCrop() },
        SettingButton { visible: !!root.file; symbol: "delete"; tip: Translation.tr("Move to the trash"); onClicked: root.trash() },
        SettingButton {
            id: moreButton
            visible: !!root.file
            symbol: "more_vert"
            tip: Translation.tr("More")
            onClicked: menu.show([
                { text: Translation.tr("Open…"), icon: "folder_open", keys: "Ctrl+O", run: () => opener.open() },
                { text: Translation.tr("Show in its folder"), icon: "drive_file_move", run: root.showInFolder },
                null,
                !root.isFont && { text: Translation.tr("Copy"), icon: "content_copy", keys: "Ctrl+C", run: root.copy },
                root.editable && { text: Translation.tr("Mirror"), icon: "flip", run: picture.mirror },
                !root.isFont && { text: Translation.tr("Use as wallpaper"), icon: "wallpaper", run: root.setWallpaper },
                null,
                !root.isFont && { text: Translation.tr("Details"), icon: "info", keys: "I", checked: root.details, run: () => root.details = !root.details },
                { text: Translation.tr("Full screen"), icon: "fullscreen", keys: "F11", run: root.toggleFull }
            ], moreButton, 0, moreButton.height + 4)
        }
    ]
    FilesMenu { id: menu }
    FileDialog {
        id: opener
        title: Translation.tr("Open an image")
        fileMode: FileDialog.OpenFiles
        currentFolder: root.file ? root.file.uri.slice(0, root.file.uri.lastIndexOf("/")) : ""
        nameFilters: [`${Translation.tr("Images")} (*.png *.jpg *.jpeg *.webp *.avif *.heic *.heif *.jxl *.gif *.svg *.bmp *.tiff *.tif)`, `${Translation.tr("Typefaces")} (*.ttf *.otf *.ttc)`]
        onAccepted: root.calmly(() => root.load(opener.selectedFiles.map(String)))
    }

    // ---- what is seen

    Rectangle {
        anchors { fill: parent; margins: root.full ? 0 : 8; topMargin: 0; rightMargin: root.details && !root.isFont ? panel.width + 16 : root.full ? 0 : 8 }
        radius: root.full ? 0 : Appearance.rounding.normal
        color: root.full ? Appearance.m3colors.m3scrim : Appearance.m3colors.m3surfaceContainerLow
        clip: true

        PictureView {
            id: picture
            anchors.fill: parent
            visible: !root.isFont && !!root.file
            source: root.isFont ? "" : root.file?.uri ?? ""
            onSwiped: by => root.go(root.index + by)
            onDoubleClicked: root.toggleFull()
        }
        Loader {
            anchors.fill: parent
            active: root.isFont && !!root.file
            sourceComponent: FontView {
                file: root.file
                onSaid: (text, failed) => root.toast.show(failed ? root.sentence(text) : text, failed)
            }
        }
        PagePlaceholder {
            shown: !root.file && !lister.busy
            icon: "image"
            title: Translation.tr("No images")
            description: lister.error || Translation.tr("Open one to see it here, along with the others in its folder")
        }
        SettingButton {
            visible: !root.file && !lister.busy
            anchors { horizontalCenter: parent.horizontalCenter; verticalCenter: parent.verticalCenter; verticalCenterOffset: 120 }
            primary: true
            buttonText: Translation.tr("Open an image")
            onClicked: opener.open()
        }

        // Shown while the mouse moves; the keyboard has its own way.
        HoverHandler {
            id: mouse
            onPointChanged: still.restart()
        }
        Timer { id: still; interval: 2200 }
        component Arrow: SettingButton {
            anchors.verticalCenter: parent?.verticalCenter
            visible: root.several && !picture.cropping
            opacity: (mouse.hovered && still.running) || hovered || visualFocus ? 1 : 0
            Behavior on opacity {
                NumberAnimation { duration: 150; easing.type: Easing.OutCubic }
            }
            implicitWidth: 44
            implicitHeight: 44
            colBackground: ColorUtils.transparentize(Appearance.colors.colSurfaceContainerHighest, 0.15)
        }
        Arrow {
            anchors { left: parent.left; leftMargin: 12 }
            symbol: "chevron_left"
            tip: Translation.tr("Previous")
            onClicked: root.go(root.index - 1)
        }
        Arrow {
            anchors { right: parent.right; rightMargin: 12 }
            symbol: "chevron_right"
            tip: Translation.tr("Next")
            onClicked: root.go(root.index + 1)
        }

        Rectangle { // Size on the screen
            visible: !root.isFont && picture.ready && !picture.cropping && !picture.changed
            anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 12 }
            opacity: (mouse.hovered && still.running) || zoomRow.focused ? 1 : 0
            Behavior on opacity {
                NumberAnimation { duration: 150; easing.type: Easing.OutCubic }
            }
            implicitWidth: zoomRow.implicitWidth + 8
            implicitHeight: 44
            radius: height / 2
            color: ColorUtils.transparentize(Appearance.colors.colSurfaceContainerHighest, 0.08)
            RowLayout {
                id: zoomRow
                readonly property bool focused: children.some(c => c.visualFocus ?? false)
                anchors.centerIn: parent
                spacing: 2
                SettingButton { symbol: "remove"; tip: Translation.tr("Smaller"); onClicked: picture.zoomBy(0.8) }
                SettingButton {
                    colBackground: "transparent"
                    colText: Appearance.colors.colOnSurface
                    implicitWidth: 78
                    buttonText: `${Math.round(picture.percent)} %`
                    tip: picture.fitted ? Translation.tr("See it at its real size") : Translation.tr("Fit to the window")
                    onClicked: picture.fitted ? picture.actual() : picture.fit()
                }
                SettingButton { symbol: "add"; tip: Translation.tr("Larger"); onClicked: picture.zoomBy(1.25) }
            }
        }

        Rectangle { // There are changes to save
            visible: picture.changed && !picture.cropping
            anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 12 }
            implicitWidth: saveRow.implicitWidth + 16
            implicitHeight: 52
            radius: height / 2
            color: Appearance.colors.colSurfaceContainerHighest
            RowLayout {
                id: saveRow
                anchors.centerIn: parent
                spacing: 6
                SettingButton { colBackground: "transparent"; colText: Appearance.colors.colOnSurface; buttonText: Translation.tr("Discard"); enabled: !work.busy; onClicked: picture.restore() }
                SettingButton { visible: !root.narrow; buttonText: Translation.tr("Save a copy"); enabled: !work.busy; onClicked: root.save(true) }
                SettingButton { primary: true; buttonText: work.busy ? Translation.tr("Saving…") : Translation.tr("Save"); enabled: !work.busy; onClicked: root.save(false) }
            }
        }
    }

    Rectangle {
        id: panel
        visible: root.details && !root.isFont
        anchors { top: parent.top; bottom: parent.bottom; right: parent.right; margins: 8; topMargin: 0 }
        width: Math.min(260, root.width * 0.4)
        radius: Appearance.rounding.normal
        color: Appearance.m3colors.m3surfaceContainerLow
        component Fact: ColumnLayout {
            id: fact
            property string name
            property string value
            Layout.fillWidth: true
            visible: fact.value.length > 0
            spacing: 1
            StyledText { text: fact.name; font.pixelSize: Appearance.font.pixelSize.smaller; color: Appearance.colors.colOnSurfaceVariant }
            StyledText { Layout.fillWidth: true; text: fact.value; textFormat: Text.PlainText; wrapMode: Text.WrapAtWordBoundaryOrAnywhere; color: Appearance.colors.colOnSurface }
        }
        ColumnLayout {
            anchors { left: parent.left; right: parent.right; top: parent.top; margins: 20 }
            spacing: 16
            Fact { name: Translation.tr("Name"); value: root.file?.name ?? "" }
            Fact { name: Translation.tr("Dimensions"); value: picture.ready && !picture.drawing ? `${picture.shownWidth} × ${picture.shownHeight}` : "" }
            Fact { name: Translation.tr("Size"); value: root.file ? root.size(root.file.size) : "" }
            Fact { name: Translation.tr("Folder"); value: root.file ? root.file.path.slice(0, root.file.path.lastIndexOf("/")) : "" }
        }
    }
}
