pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell.Hyprland
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * The dialog with which another program opens or saves a file. `request` says what it asks for (see `question` in
 * `files/portal.rs`), and it is answered once: with what has been chosen, or without anything if it was cancelled.
 */
ApplicationWindow {
    id: root
    LayoutMirroring.enabled: Translation.rightToLeft
    LayoutMirroring.childrenInherit: true
    required property var request
    readonly property bool saving: request.kind === "save"
    readonly property bool folders: request.kind === "folder"
    readonly property bool roomForPlaces: width > 700
    readonly property bool roomForPreview: width > 860 && !folders && !saving
    readonly property bool tight: width < 560
    readonly property var prefs: FilesEngine.settings
    property FilesTab tab: null
    readonly property var tabs: tab ? [tab] : []

    property int filter: request.filter
    property var choices: Object.assign({}, ...request.choices.map(c => ({ [c.id]: c.value })))
    property string chosen: "" // The file whose name is in the field: that name may not be the real one
    property bool asking: false
    property bool done: false

    signal answered(var answer)
    signal closed()

    visible: true
    minimumWidth: 480
    minimumHeight: 400
    title: request.title || (saving ? Translation.tr("Save file") : folders ? Translation.tr("Choose a folder") : request.multiple ? Translation.tr("Open files") : Translation.tr("Open file"))
    color: Appearance.m3colors.m3background

    Component {
        id: tabComponent
        FilesTab {}
    }

    Component.onCompleted: {
        // Once: tied to the screen, it would undo the size that the user or Hyprland give it
        root.width = Math.min(1080, Math.round(Screen.width * 0.86));
        root.height = Math.min(700, Math.round(Screen.height * 0.82));
        root.tab = tabComponent.createObject(root, { viewId: FilesEngine.nextId++, single: !request.multiple, accept: root.accepted(filter) });
        root.tab.go(request.start, request.select.length > 0 ? request.select : null);
        if (saving) {
            root.chosen = request.select[0] ?? "";
            nameField.text = request.name;
            nameField.start();
        } else {
            view.forceActiveFocus();
        }
    }

    onActiveChanged: if (active) FilesEngine.discover(false)
    onClosing: {
        root.answer([]);
        root.tab.close();
        root.closed();
    }

    // Without the window that asked for it, nobody wants the answer
    Connections {
        target: Hyprland
        enabled: (root.request.parent ?? "") !== ""
        function onRawEvent(event) {
            if (event.name === "closewindow" && `0x${event.data}` === root.request.parent) root.dismiss();
        }
    }

    // Answering

    function answer(uris) {
        if (root.done) return;
        root.done = true;
        root.answered({ uris: uris, filter: root.request.filters.length > 0 ? root.filter : null, choices: root.choices });
    }

    function dismiss() {
        root.close();
    }

    function finish(uris) {
        root.answer(uris);
        root.close();
    }

    readonly property bool canAccept: {
        if (!tab || asking) return false;
        if (saving) return nameField.text.trim() !== "" && tab.isFolder;
        if (folders) return tab.selection.size > 0 || tab.isFolder && tab.error === "" && !tab.loading;
        return tab.selection.size > 0;
    }

    /** The folder that would be chosen now, when it is only one. */
    readonly property string goal: {
        if (!folders || !tab) return "";
        const rows = tab.selected;
        return rows.length === 1 ? rows[0].n : rows.length === 0 && tab.isFolder ? tab.title : "";
    }

    function accept() {
        if (!root.canAccept) return;
        if (root.saving) {
            root.save(nameField.text);
            return;
        }
        const rows = root.tab.selectedRows();
        if (root.folders) root.give("folder", rows.length > 0 ? rows.map(r => r.u) : [root.tab.uri]);
        else root.activate(rows);
    }

    function give(what, uris) {
        root.check({ what: what, uris: uris }, r => root.finish(r.uris));
    }

    /** Asks the engine whether it can be done. */
    function check(question, done) {
        if (root.asking) return;
        root.asking = true;
        FilesEngine.ask(Object.assign({ do: "pick" }, question), r => {
            root.asking = false;
            if (r.error) toast.show(root.sentence(r.error), true);
            else done(r);
        });
    }

    function save(name) {
        root.check({ what: "save", base: root.tab.uri, name: name, chosen: root.chosen }, r => {
            if (r.enter) {
                nameField.text = "";
                root.tab.go(r.enter, null);
            } else if (r.exists) {
                const d = askComponent.createObject(root, {
                    title: Translation.tr("Replace “%1”?").arg(r.exists), action: Translation.tr("Replace"), danger: true,
                    text: Translation.tr("There is already a file with that name in “%1”. What it has now will be lost.").arg(r.folder)
                });
                d.accepted.connect(() => root.finish([r.uri]));
                d.open();
            } else {
                root.finish([r.uri]);
            }
        });
    }

    /** With a double click or Enter: folders are entered, and files are what is wanted. */
    function activate(rows) {
        const dirs = rows.filter(r => r.d);
        if (rows.length === 1 && dirs.length === 1) {
            root.tab.go(dirs[0].u, null);
            view.forceActiveFocus();
        } else if (dirs.length > 0) {
            toast.show(root.folders ? Translation.tr("Open one folder at a time") : Translation.tr("There is a folder among what is selected, and only files can be opened here"), true);
        } else if (root.saving && rows.length === 1) {
            root.take(rows[0]);
            root.save(nameField.text);
        } else if (rows.length > 0) {
            root.give("open", rows.map(r => r.u));
        }
    }

    /** The name of an existing file, to save in its place. */
    function take(row) {
        nameField.text = row.n;
        root.chosen = row.u;
    }
    Connections {
        target: root.saving ? root.tab : null
        function onSelectionRevisionChanged() {
            const rows = root.tab.selectedRows();
            // Not the one it has just been opened with: its name is there already
            if (rows.length === 1 && !rows[0].d && !nameField.activeFocus) root.take(rows[0]);
        }
    }

    // Kinds of files

    function accepted(index) {
        const f = root.request.filters[index];
        return { globs: f?.globs ?? [], types: f?.types ?? [], dirs: root.folders };
    }

    function setFilter(index) {
        if (index === root.filter) return;
        root.filter = index;
        root.tab.accept = root.accepted(index);
        if (!root.saving || nameField.text === "") return;
        const before = nameField.text;
        FilesEngine.ask({ do: "pick", what: "name", name: before, kinds: root.request.filters.map(f => f.globs), to: index }, r => {
            if (r.name && r.name !== before && nameField.text === before) nameField.text = r.name;
        });
    }

    // What FilesDevices and the rest of the parts need of a window

    function capital(text) {
        return text.charAt(0).toUpperCase() + text.slice(1);
    }
    function sentence(text) {
        return root.capital(text) + (/[.!?]$/.test(text) ? "" : ".");
    }
    function askEngine(request) {
        FilesEngine.ask(request, r => {
            if (r.error) toast.show(root.sentence(r.error), true);
        });
    }

    function newFolder() {
        const t = root.tab;
        if (!t.canWrite) return;
        const d = folderComponent.createObject(root);
        d.accepted.connect(name => FilesEngine.start("mkdir", { to: t.uri, name: name }, root, r => {
            if (r.state === "failed") toast.show(root.sentence(r.error), true);
            else if (r.results?.length > 0) t.go(r.results[0], null);
            view.forceActiveFocus();
        }));
        d.open();
    }

    function zoom(steps) {
        if (root.prefs.view === "grid") FilesEngine.set("gridSize", Math.max(48, Math.min(256, root.prefs.gridSize + steps * 16)));
        else FilesEngine.set("listSize", Math.max(20, Math.min(64, root.prefs.listSize + steps * 4)));
    }

    function toggleFilter() {
        const again = root.tab.filtering;
        root.tab.filtering = true;
        filterBar.start(again);
    }

    function menuItems() {
        const t = root.tab, grid = root.prefs.view === "grid";
        const by = (key, text) => ({ text: text, checked: t.by === key, run: () => t.sort(key, t.by === key ? t.desc : key === "size" || key === "date") });
        const go = p => () => p.uri ? t.go(p.start || p.uri, null) : devices.driveAction("open", p);
        const places = [...sidebar.places, ...FilesEngine.favorites].map(p => ({ text: p.name, icon: p.icon ?? "folder", run: go(p) }));
        const drives = FilesEngine.drives.map(d => ({ text: sidebar.driveName(d), icon: d.icon, run: go(d) }));
        return [
            !root.roomForPlaces && { text: Translation.tr("Places"), icon: "folder_open", items: [...places, null, ...drives] },
            !root.saving && !root.folders ? undefined : { text: Translation.tr("New folder"), icon: "create_new_folder", keys: "Ctrl+Shift+N", enabled: t.canWrite, run: root.newFolder },
            { text: grid ? Translation.tr("See as a list") : Translation.tr("See as tiles"), icon: grid ? "view_list" : "grid_view", keys: grid ? "Ctrl+2" : "Ctrl+1", run: () => FilesEngine.set("view", grid ? "list" : "grid") },
            { text: Translation.tr("Sort by"), icon: "sort", items: [by("name", Translation.tr("Name")), by("size", Translation.tr("Size")), by("type", Translation.tr("Type")),
                by("date", Translation.tr("Modified")), null, { text: Translation.tr("Descending"), checked: t.desc, run: () => t.sort(t.by, !t.desc) }] },
            { text: Translation.tr("Show hidden files"), icon: "visibility", checked: root.prefs.hidden, keys: "Ctrl+H", run: () => FilesEngine.set("hidden", !root.prefs.hidden) },
            request.multiple ? { text: Translation.tr("Select all"), icon: "select_all", keys: "Ctrl+A", run: () => t.selectAll() } : undefined,
            null,
            { text: Translation.tr("Reload"), icon: "refresh", keys: "F5", run: () => t.reload() }
        ];
    }

    FilesMenu { id: menu }
    FilesDevices {
        id: devices
        window: root
        notices: toast
        places: sidebar
    }
    Component { id: askComponent; AskDialog {} }
    Component { id: folderComponent; PickerNameDialog {} }

    component Key: Shortcut {
        required property var run
        context: Qt.WindowShortcut
        onActivated: run()
    }
    Key { sequences: ["Ctrl+Return", "Ctrl+Enter"]; run: root.accept }
    Key { sequences: ["Ctrl+W", "Ctrl+Q"]; run: root.dismiss }
    Key { sequences: ["Ctrl+L", "F6"]; run: () => pathBar.edit() }
    Key { sequences: ["Ctrl+F"]; run: root.toggleFilter }
    Key { sequences: [`Alt+${Mirror.back}`, "Back"]; run: () => root.tab.goBack() }
    Key { sequences: [`Alt+${Mirror.forward}`, "Forward"]; run: () => root.tab.goForward() }
    Key { sequences: ["Alt+Up"]; run: () => root.tab.goUp() }
    Key { sequences: ["Alt+Home"]; run: () => root.tab.go(FilesEngine.home, null) }
    Key { sequences: ["F5", "Ctrl+R"]; run: () => root.tab.reload() }
    Key { sequences: ["Ctrl+H"]; run: () => FilesEngine.set("hidden", !root.prefs.hidden) }
    Key { sequences: ["Ctrl+1"]; run: () => FilesEngine.set("view", "grid") }
    Key { sequences: ["Ctrl+2"]; run: () => FilesEngine.set("view", "list") }
    Key { sequences: ["Ctrl++", "Ctrl+="]; run: () => root.zoom(1) }
    Key { sequences: ["Ctrl+-"]; run: () => root.zoom(-1) }
    Key { sequences: ["F3"]; run: () => FilesEngine.set("preview", !root.prefs.preview) }
    Key { sequences: ["Ctrl+Shift+N"]; run: root.newFolder }

    // Drawing

    ColumnLayout {
        anchors.fill: parent
        anchors.margins: 8
        spacing: 6
        // Here and not as a shortcut, which would go before the fields that close something of their own
        Keys.onEscapePressed: {
            if (root.tab.filtering) {
                root.tab.closeFilter();
                view.forceActiveFocus();
            } else {
                root.dismiss();
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.preferredHeight: 38
            Layout.leftMargin: 14
            spacing: 12
            StyledText {
                Layout.fillWidth: true
                Layout.maximumWidth: implicitWidth + 1
                text: root.title
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: Appearance.colors.colOnLayer0
                Accessible.role: Accessible.Heading
                Accessible.name: root.title
                font {
                    family: Appearance.font.family.title
                    pixelSize: Appearance.font.pixelSize.larger
                    variableAxes: Appearance.font.variableAxes.title
                }
            }
            StyledText {
                Layout.fillWidth: true
                text: root.title.includes(root.request.program) ? "" : root.request.program
                textFormat: Text.PlainText
                elide: Text.ElideRight
                color: Appearance.colors.colSubtext
            }
            FilesButton {
                visible: Config.options?.windows.showTitlebar ?? true
                symbol: "close"
                tip: Translation.tr("Cancel") + "  Esc"
                onClicked: root.dismiss()
            }
        }

        RowLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 8

            FilesSidebar {
                id: sidebar
                visible: root.roomForPlaces
                Layout.fillHeight: true
                Layout.preferredWidth: 208
                Layout.maximumWidth: 208
                uri: root.tab?.uri ?? ""
                // Nothing is opened from the trash, and what is recent are files and not places to save in
                without: root.saving || root.folders ? ["trash:///", "recent:///"] : ["trash:///"]
                onGo: uri => {
                    root.tab.go(uri, null);
                    view.forceActiveFocus();
                }
                onDropped: uris => root.reveal(uris)
                onDriveAction: (what, drive) => devices.driveAction(what, drive)
            }

            ColumnLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                spacing: 6

                RowLayout {
                    Layout.fillWidth: true
                    spacing: 2
                    FilesButton {
                        symbol: "arrow_back"
                        tip: Translation.tr("Back") + "  Alt+" + Mirror.backKey
                        enabled: (root.tab?.back.length ?? 0) > 0
                        onClicked: root.tab.goBack()
                    }
                    FilesButton {
                        symbol: "arrow_forward"
                        tip: Translation.tr("Forward") + "  Alt+" + Mirror.forwardKey
                        visible: !root.tight
                        enabled: (root.tab?.forward.length ?? 0) > 0
                        onClicked: root.tab.goForward()
                    }
                    FilesButton {
                        symbol: "arrow_upward"
                        tip: Translation.tr("Up one folder") + "  Alt+↑"
                        enabled: (root.tab?.parentUri ?? "") !== ""
                        onClicked: root.tab.goUp()
                    }
                    FilesPathBar {
                        id: pathBar
                        Layout.fillWidth: true
                        Layout.leftMargin: 6
                        Layout.rightMargin: 6
                        tab: root.tab
                        onGo: uri => root.tab.go(uri, null)
                        onDropped: uris => root.reveal(uris)
                        onFinished: view.forceActiveFocus()
                    }
                    FilesButton {
                        visible: root.saving || root.folders
                        enabled: root.tab?.canWrite ?? false
                        symbol: "create_new_folder"
                        tip: Translation.tr("New folder") + "  Ctrl+Shift+N"
                        onClicked: root.newFolder()
                    }
                    FilesButton {
                        symbol: "search"
                        tip: Translation.tr("Filter and search") + "  Ctrl+F"
                        toggled: root.tab?.filtering ?? false
                        onClicked: root.tab.filtering ? root.tab.closeFilter() : root.toggleFilter()
                    }
                    FilesButton {
                        visible: root.roomForPreview
                        symbol: "right_panel_open"
                        tip: Translation.tr("Preview") + "  F3"
                        toggled: root.prefs.preview
                        onClicked: FilesEngine.set("preview", !root.prefs.preview)
                    }
                    FilesButton {
                        id: moreButton
                        symbol: "more_vert"
                        tip: Translation.tr("More options")
                        onClicked: menu.show(root.menuItems(), moreButton, Translation.rightToLeft ? 260 : moreButton.width - 260, moreButton.height + 6)
                    }
                }

                RowLayout {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    spacing: 8

                    Rectangle {
                        Layout.fillWidth: true
                        Layout.fillHeight: true
                        radius: Appearance.rounding.normal
                        color: Appearance.colors.colLayer1

                        ColumnLayout {
                            anchors.fill: parent
                            spacing: 0

                            FilesFilter {
                                id: filterBar
                                tab: root.tab
                                view: view
                                Layout.fillWidth: true
                                Layout.margins: 10
                                Layout.bottomMargin: 4
                                onActivate: rows => root.activate(rows)
                            }

                            FilesView {
                                id: view
                                Layout.fillWidth: true
                                Layout.fillHeight: true
                                Layout.topMargin: grid ? 6 : 0
                                Layout.bottomMargin: 6
                                tab: root.tab
                                nothing: {
                                    const kind = root.request.filters[root.filter]?.name ?? "";
                                    if (root.folders) return { title: Translation.tr("There are no folders here"), text: "" };
                                    if (kind !== "" && (root.tab?.total ?? 0) > 0) return { title: Translation.tr("There is nothing here that can be chosen"), text: Translation.tr("Only this is shown: %1").arg(kind) };
                                    return { title: root.tab?.isRecent ? Translation.tr("No recent files") : Translation.tr("This folder is empty"), text: "" };
                                }
                                onActivate: rows => root.activate(rows)
                                onMenu: (rows, x, y) => menu.show(root.menuItems(), view, x, y)
                                onDropped: uris => root.reveal(uris)
                                onZoom: steps => root.zoom(steps)
                                onReconnect: devices.reconnect(root.tab)
                                onGiveUp: root.tab.back.length > 0 ? root.tab.goBack() : root.tab.go(FilesEngine.home, null)
                                onTyped: text => {
                                    // An address, as in other dialogs
                                    if (text === "/" || text === "~") {
                                        pathBar.edit(text);
                                        return;
                                    }
                                    root.tab.filtering = true;
                                    root.tab.setFilter(root.tab.filter + text, root.tab.deep);
                                    filterBar.start(false);
                                }
                                Keys.onPressed: event => root.viewKey(event)
                            }
                        }

                        FilesToast {
                            id: toast
                            anchors.horizontalCenter: parent.horizontalCenter
                            anchors.bottom: parent.bottom
                            anchors.bottomMargin: 16
                        }
                    }

                    Loader {
                        active: root.prefs.preview && root.roomForPreview && root.tab !== null
                        visible: active
                        Layout.preferredWidth: 264
                        Layout.fillHeight: true
                        sourceComponent: FilesPreview {
                            tab: root.tab
                            folderToo: false // Measuring the whole home folder only to save a picture would be a waste
                            onOpenIt: rows => root.activate(rows)
                        }
                    }
                }
            }
        }

        // What the program lets the user decide
        Flow {
            visible: root.request.choices.length > 0
            Layout.fillWidth: true
            Layout.leftMargin: 14
            Layout.rightMargin: 14
            spacing: 16
            Repeater {
                model: root.request.choices
                Loader {
                    id: choice
                    required property var modelData
                    function set(value) {
                        root.choices = Object.assign({}, root.choices, { [modelData.id]: value });
                    }
                    sourceComponent: modelData.options.length > 0 ? listComponent : checkComponent
                    Component {
                        id: checkComponent
                        FilesCheck {
                            height: 36 // Like the lists beside it
                            text: choice.modelData.name
                            checked: choice.modelData.value === "true"
                            onToggled: choice.set(checked ? "true" : "false")
                        }
                    }
                    Component {
                        id: listComponent
                        RowLayout {
                            spacing: 10
                            StyledText {
                                text: choice.modelData.name
                                textFormat: Text.PlainText
                                color: Appearance.colors.colOnLayer0
                            }
                            StyledComboBox {
                                Layout.preferredWidth: 200
                                implicitHeight: 36
                                Accessible.name: `${choice.modelData.name}: ${displayText}`
                                textRole: "name"
                                model: choice.modelData.options
                                currentIndex: Math.max(0, choice.modelData.options.findIndex(o => o.id === choice.modelData.value))
                                onActivated: index => choice.set(choice.modelData.options[index].id)
                            }
                        }
                    }
                }
            }
        }

        GridLayout {
            id: footer
            readonly property bool stacked: root.saving && root.width < 900
            Layout.fillWidth: true
            Layout.leftMargin: 14
            Layout.rightMargin: 6
            Layout.topMargin: 2
            Layout.bottomMargin: 4
            columns: stacked ? 1 : 2
            columnSpacing: 12
            rowSpacing: 8

            RowLayout {
                visible: root.saving
                Layout.fillWidth: true
                spacing: 12
                StyledText {
                    text: Translation.tr("Name")
                    color: Appearance.colors.colOnLayer0
                }
                FilesField {
                    id: nameField
                    Layout.fillWidth: true
                    Accessible.name: Translation.tr("Name")
                    onTextEdited: root.chosen = ""
                    onAccepted: root.accept()
                    /** To write another name without losing the ending. */
                    function start() {
                        forceActiveFocus();
                        const at = text.search(/\.(tar\.)?[^.\s]{1,11}$/i);
                        if (at > 0) select(0, at);
                        else selectAll();
                    }
                }
            }

            RowLayout {
                Layout.fillWidth: !root.saving || footer.stacked
                spacing: 8
                StyledText {
                    readonly property string trouble: {
                        const h = root.tab?.head ?? {};
                        if (!root.saving || root.tab?.error !== "" || h.writable === undefined) return "";
                        if (!root.tab.canWrite) return Translation.tr("You can't save in this folder");
                        return h.total > 0 && root.tab.isFolder && h.free < 65536 ? Translation.tr("There is no space left on this disk") : "";
                    }
                    visible: !root.saving || footer.stacked || trouble !== ""
                    Layout.fillWidth: true
                    Layout.maximumWidth: root.saving && !footer.stacked ? implicitWidth + 1 : Number.POSITIVE_INFINITY
                    text: trouble !== "" ? trouble : root.saving ? "" : root.goal !== "" ? Translation.tr("Folder: %1").arg(root.goal) : root.tab?.summary() ?? ""
                    textFormat: Text.PlainText
                    elide: Text.ElideMiddle
                    color: trouble !== "" ? Appearance.colors.colError : Appearance.colors.colSubtext
                    // Later: while the folder arrives, what depends on it changes piece by piece
                    onTroubleChanged: Qt.callLater(warn)
                    property string warned: ""
                    function warn() {
                        if (trouble !== "" && trouble !== warned) Accessible.announce(trouble);
                        warned = trouble;
                    }
                }
                StyledComboBox {
                    visible: root.request.filters.length > 1
                    Layout.fillWidth: false
                    Layout.preferredWidth: root.tight ? 130 : 210
                    implicitHeight: 38
                    Accessible.name: `${Translation.tr("Kind of files")}: ${displayText}`
                    description: Translation.tr("Kind of files")
                    textRole: "name"
                    model: root.request.filters
                    currentIndex: root.filter
                    onActivated: index => root.setFilter(index)
                }
                FilesDialogButton {
                    buttonText: Translation.tr("Cancel")
                    onClicked: root.dismiss()
                }
                FilesDialogButton {
                    main: true
                    enabled: root.canAccept
                    opacity: enabled ? 1 : 0.5
                    buttonText: root.request.accept || (root.saving ? Translation.tr("Save") : root.folders ? Translation.tr("Choose this folder") : Translation.tr("Open"))
                    onClicked: root.accept()
                }
            }
        }
    }

    /** What is dropped on the dialog is looked for, not copied. */
    function reveal(uris) {
        const uri = uris[0] ?? "";
        const at = uri.lastIndexOf("/");
        if (at > 7) root.tab.go(uri.slice(0, at), [uri]);
        view.forceActiveFocus();
    }

    function viewKey(event) {
        const t = root.tab, ctrl = event.modifiers & Qt.ControlModifier, shift = event.modifiers & Qt.ShiftModifier;
        event.accepted = true;
        switch (event.key) {
        case Qt.Key_Return: case Qt.Key_Enter:
            if (!ctrl) {
                if (t.selection.size > 0) root.activate(t.selectedRows());
                else if (root.saving) nameField.start();
                else if (root.folders) root.accept();
                return;
            }
            break;
        case Qt.Key_Backspace: t.back.length > 0 && !t.isFolder ? t.goBack() : t.goUp(); return;
        case Qt.Key_Menu: case Qt.Key_F10:
            if (event.key === Qt.Key_F10 && !shift) break;
            menu.show(root.menuItems(), view, Translation.rightToLeft ? view.width - 40 : 40, 40);
            return;
        case Qt.Key_A:
            if (!ctrl || !root.request.multiple) break;
            shift ? t.clearSelection() : t.selectAll();
            return;
        }
        event.accepted = false;
    }
}
