pragma ComponentBehavior: Bound
import QtQuick
import "ids.js" as Ids
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions

/**
 * A window of Archivos: puts the parts together and says what each action does.
 */
ApplicationWindow {
    id: root
    LayoutMirroring.enabled: Translation.rightToLeft
    LayoutMirroring.childrenInherit: true
    readonly property bool roomForPlaces: width > 720
    readonly property bool roomForPreview: width > 860
    readonly property bool tight: width < 480
    property var place: ({}) // Where to start: { uri, select, properties, choose }
    property var tabs: []
    property int current: 0
    readonly property FilesTab tab: tabs[current] ?? null
    readonly property var prefs: FilesEngine.settings
    property bool canPaste: false
    // The disks are looked at after each task, and the folder only on entering
    readonly property real free: {
        const uri = tab?.uri ?? "";
        if (tab?.isFar) return tab.head.free ?? 0;
        const disks = FilesEngine.drives.filter(d => d.uri && (uri === d.uri || uri.startsWith(d.uri.endsWith("/") ? d.uri : d.uri + "/")));
        return disks.sort((a, b) => b.uri.length - a.uri.length)[0]?.free ?? tab?.head.free ?? 0;
    }
    property var closedTabs: []
    signal closed()

    visible: true
    width: 1100
    height: 720
    minimumWidth: 480
    minimumHeight: 360
    title: tab ? `${tab.title} - ${Translation.tr("Files")}` : Translation.tr("Files")
    color: Appearance.m3colors.m3background

    Component {
        id: tabComponent
        FilesTab {}
    }

    function addTab(uri, select) {
        const t = tabComponent.createObject(root, { viewId: FilesEngine.nextId++ });
        root.tabs = [...root.tabs, t];
        root.current = root.tabs.length - 1;
        t.go(uri || FilesEngine.home, select ?? null);
        return t;
    }

    function closeTab(index) {
        if (root.tabs.length === 1) {
            root.close();
            return;
        }
        const t = root.tabs[index];
        root.closedTabs = [...root.closedTabs, t.uri];
        const next = root.current > index || root.current === root.tabs.length - 1 ? Math.max(0, root.current - 1) : root.current;
        root.tabs = root.tabs.filter(x => x !== t);
        root.current = Math.min(next, root.tabs.length - 1);
        t.close();
        t.destroy();
        view.forceActiveFocus();
    }

    Component.onCompleted: {
        const t = addTab(place.uri, place.select?.length ? place.select : null);
        if (place.properties) root.showProperties(place.select.map(u => ({ u: u, n: root.nameOf(u), s: 0, t: 0, k: "file" })));
        if (place.choose) root.openWith(place.select.map(u => ({ u: u, n: root.nameOf(u) })));
        view.forceActiveFocus();
        root.checkClipboard();
    }

    onActiveChanged: if (active) {
        root.checkClipboard();
        FilesEngine.discover(false);
        if (tab?.isRecent) tab.reload();
    }
    onCurrentChanged: view?.forceActiveFocus()

    onClosing: event => {
        const mine = FilesEngine.jobs.filter(j => j.window === root);
        if (mine.length > 0 && !root.leaving) {
            event.accepted = false;
            const d = askComponent.createObject(root, {
                title: Translation.tr("There is work in progress"),
                text: Translation.tr("You can close the window and it will finish on its own. If it needs to ask something, it will stop there."),
                action: Translation.tr("Close and finish"), other: Translation.tr("Cancel the work")
            });
            d.accepted.connect(() => root.leave());
            d.otherChosen.connect(() => {
                mine.forEach(j => FilesEngine.cancel(j.id));
                root.leave();
            });
            d.open();
            return;
        }
        root.tabs.forEach(t => t.close());
        root.closed();
    }
    property bool leaving: false
    function leave() {
        root.leaving = true;
        FilesEngine.orphan(root);
        root.close();
    }

    // Actions

    function checkClipboard(then) {
        FilesEngine.ask({ do: "clip" }, r => {
            root.canPaste = (r.uris?.length ?? 0) > 0 || (r.picture ?? false);
            if (!r.cut && FilesEngine.cut.size > 0) FilesEngine.cut = Ids.texts([]);
            FilesEngine.templates = r.templates ?? [];
            then?.();
        });
    }
    Connections {
        target: FilesEngine
        function onFilesCopied() {
            clipTimer.restart();
        }
    }
    Timer {
        id: clipTimer
        interval: 250
        onTriggered: root.checkClipboard()
    }

    function capital(text) {
        return text.charAt(0).toUpperCase() + text.slice(1);
    }

    function nameOf(uri) {
        const known = root.tabs.find(t => t.uri === uri);
        if (known) return known.title;
        try {
            return decodeURIComponent(uri.split("/").pop());
        } catch (e) {
            return unescape(uri.split("/").pop());
        }
    }

    /** Runs a task and shows how it ended. */
    function run(kind, request, after) {
        const t = root.tab;
        FilesEngine.start(kind, request, root, r => {
            const n = Math.max(r.results?.length ?? 0, request.uris?.length ?? 0);
            if (r.state === "failed") {
                if (after?.(r) !== true) toast.show(root.capital(r.error) + (/[.!?]$/.test(r.error) ? "" : "."), true);
                return;
            }
            // What arrived is left selected
            const shown = ["copy", "move", "paste", "drop", "duplicate", "link", "mkdir", "mkfile", "rename", "compress", "extract", "undo", "redo"];
            if (r.results?.length > 0 && shown.includes(kind) && root.tabs.includes(t)) {
                const here = r.results.filter(u => u.slice(0, u.lastIndexOf("/")) === (t.uri === "file:///" ? "file://" : t.uri));
                if (here.length > 0) t.expect(here);
            }
            if (after?.(r) === true) return;
            if (r.notes?.length > 0) {
                const more = r.notes.length > 1 ? " " + Translation.tr("(and %1 more)").arg(r.notes.length - 1) : "";
                toast.show(root.capital(r.notes[0]) + more, true);
                return;
            }
            if (r.state === "cancelled") {
                toast.show(Translation.tr("Cancelled"), false, r.changed && !["undo", "redo"].includes(kind) ? Translation.tr("Undo") : "", root.undo);
                return;
            }
            const said = root.summary(kind, n, request.toName ?? "");
            if (said) toast.show(said, false, ["delete", "empty", "undo", "redo"].includes(kind) ? "" : Translation.tr("Undo"), root.undo);
        });
    }

    function summary(kind, n, to) {
        const items = FilesEngine.count(n);
        switch (kind) {
        case "trash": return Translation.tr("%1 in the trash").arg(items);
        case "delete": return Translation.tr("%1 deleted").arg(items);
        case "empty": return Translation.tr("The trash is now empty");
        case "restore": return Translation.tr("%1 restored").arg(items);
        case "copy": case "duplicate": return Translation.tr("%1 copied").arg(items);
        case "move": case "drop": return to ? Translation.tr("%1 now in %2").arg(items).arg(to) : "";
        case "extract": return Translation.tr("Extracted");
        case "compress": return Translation.tr("Archive created");
        case "undo": return Translation.tr("Undone");
        case "redo": return Translation.tr("Redone");
        }
        return "";
    }

    function undo() {
        if (FilesEngine.undoKind !== "") root.run("undo", {});
    }
    function redo() {
        if (FilesEngine.redoKind !== "") root.run("redo", {});
    }

    function activate(rows, newTab) {
        const dirs = rows.filter(r => r.d), files = rows.filter(r => !r.d);
        if (dirs.length === 1 && files.length === 0 && !newTab) {
            root.tab.go(dirs[0].u, null);
            return;
        }
        dirs.forEach(d => root.addTab(d.u));
        if (files.length === 0) return;
        const broken = files.find(r => r.b);
        if (broken) {
            toast.show(Translation.tr("“%1” is a link to something that no longer exists.").arg(broken.n), true);
            return;
        }
        const archive = files.length === 1 && files[0].k === "archive";
        FilesEngine.ask({ do: "open", uris: files.map(r => r.u) }, r => {
            if (r.choose) root.openWith(files, root.capital(r.error) + ".");
            else if (r.error) toast.show(root.capital(r.error) + ".", true);
        });
    }

    function openWith(rows, note) {
        const uris = rows.map(r => r.u);
        FilesEngine.ask({ do: "programs", uris: uris }, p => {
            const d = openWithComponent.createObject(root, {
                programs: p, note: note ?? "", about: rows.length === 1 ? rows[0].n : FilesEngine.count(rows.length)
            });
            d.accepted.connect(app => root.openIn(uris, app));
            d.open();
        });
    }

    function openIn(uris, app) {
        FilesEngine.ask({ do: "open", uris: uris, app: app }, r => {
            if (r.error) toast.show(root.capital(r.error) + ".", true);
        });
    }

    function send(kind, uris, to) {
        root.run(kind, { uris: uris, to: to, toName: root.nameOf(to) });
    }

    function drop(uris, to, action, ours) {
        if (to.startsWith("trash:")) root.trash(uris);
        else root.send(action === "link" ? "link" : ours && action !== "copy" ? "drop" : "copy", uris, to);
    }

    function trash(uris) {
        if (uris.length > 0) root.run("trash", { uris: uris });
    }

    function deleteForever(rows) {
        if (rows.length === 0) return;
        const d = askComponent.createObject(root, {
            title: rows.length === 1 ? Translation.tr("Delete “%1”?").arg(rows[0].n) : Translation.tr("Delete %1?").arg(FilesEngine.count(rows.length)),
            text: Translation.tr("It will not go to the trash and you will not be able to get it back."),
            action: Translation.tr("Delete permanently"), danger: true
        });
        d.accepted.connect(() => root.run("delete", { uris: rows.map(r => r.u) }));
        d.open();
    }

    function emptyTrash() {
        const d = askComponent.createObject(root, {
            title: Translation.tr("Empty the trash?"), danger: true, action: Translation.tr("Empty trash"),
            text: Translation.tr("Everything in it will be deleted permanently, also what is on other disks.")
        });
        d.accepted.connect(() => root.run("empty", {}));
        d.open();
    }

    function paste(to) {
        const cut = FilesEngine.cut.size > 0;
        root.run("paste", { to: to, toName: root.nameOf(to) }, () => {
            FilesEngine.cut = Ids.texts([]);
            clipTimer.restart();
        });
    }

    function create(kind, name, like) {
        const t = root.tab;
        root.run(kind, { to: t.uri, name: name, like: like ?? "" }, r => {
            if (r.state !== "ok" || t !== root.tab) return false;
            t.renameExpected = true;
            t.settle();
            return true;
        });
    }

    function rename(rows) {
        if (rows.length === 1) {
            const i = root.tab.order.indexOf(rows[0].i);
            root.tab.reveal(i);
            root.tab.renaming = rows[0].i;
        } else if (rows.length > 1) {
            const d = renameComponent.createObject(root, { rows: rows });
            d.accepted.connect(pairs => root.run("rename", { pairs: pairs }));
            d.open();
        }
    }

    function compress(rows) {
        const t = root.tab;
        const d = compressComponent.createObject(root, { rows: rows });
        d.accepted.connect((name, format) => root.run("compress", { uris: rows.map(r => r.u), to: t.uri, name: name, format: format }));
        d.open();
    }

    function extract(rows, to, password) {
        root.run("extract", { uris: rows.map(r => r.u), to: to, password: password ?? "" }, r => {
            if (r.state !== "failed" || r.error !== "tiene contraseña") return false;
            const d = askComponent.createObject(root, {
                title: Translation.tr("“%1” has a password").arg(rows[0].n), action: Translation.tr("Extract"), password: true,
                error: password ? Translation.tr("That password is not correct") : ""
            });
            d.accepted.connect(text => root.extract(rows, to, text));
            d.open();
            return true;
        });
    }

    function showProperties(rows) {
        if (rows.length > 0) propertiesComponent.createObject(root, { rows: rows, window: root }).open();
    }

    function folderRow() {
        return { n: root.tab.title, u: root.tab.uri, d: true, k: "folder", s: 0, t: 0, m: "inode/directory" };
    }

    function copyPath(uris) {
        Quickshell.clipboardText = uris.map(u => pathBar.plain(u)).join("\n");
        toast.show(uris.length === 1 ? Translation.tr("Path copied") : Translation.tr("Paths copied"), false);
    }

    function connectDialog(props, answer) {
        const d = connectComponent.createObject(root, props);
        d.connected.connect(uri => root.tab.go(uri, null));
        if (answer) d.need = answer;
        d.open();
    }

    /** `then` instead of going to its folder. */
    function openServer(server, then) {
        const request = server.found ? { do: "connect", address: server.id, kind: server.kind } : { do: "connect", server: server.id };
        const t = root.tab;
        FilesEngine.connectTo(server.id, request, r => {
            if (r.uri) then ? then() : root.tabs.includes(t) && t.go(r.start || r.uri, null);
            else if (r.need) root.connectDialog({ server: server.found ? "" : server.id, address: server.id, name: server.name, kind: server.kind, user: server.user ?? "" }, r);
            else toast.show(root.capital(r.error ?? "") + ".", true);
        });
    }

    function openPhone(phone, then) {
        const t = root.tab;
        FilesEngine.connectTo(phone.id, { do: "phone", phone: phone.id }, r => {
            if (r.uri) {
                then ? then() : root.tabs.includes(t) && t.go(r.uri, null);
                return;
            }
            if (!r.locked) {
                toast.show(root.capital(r.error ?? "") + ".", true);
                return;
            }
            const d = askComponent.createObject(root, {
                title: Translation.tr("“%1” is locked").arg(phone.name), action: Translation.tr("Try again"),
                text: Translation.tr("Unlock its screen. If it asks what to use USB for, choose “File transfer”.")
            });
            d.accepted.connect(() => root.openPhone(phone, then));
            d.open();
        });
    }

    function leaveFar(place, force) {
        root.tabs.filter(t => t.uri === place.uri || t.uri.startsWith(place.uri + "/")).forEach(t => t.go(FilesEngine.home, null));
        FilesEngine.ask(Object.assign({ do: "disconnect", force: force }, place.phone ? { phone: place.id } : { server: place.id }), r => {
            if (r.busy) {
                const d = askComponent.createObject(root, {
                    title: Translation.tr("“%1” is in use").arg(place.name), action: Translation.tr("Disconnect anyway"), danger: true,
                    text: r.busy.length > 0 ? Translation.tr("%1 has files of it open. What is not saved would be lost.").arg(r.busy.join(", ")) : Translation.tr("Some program has files of it open. What is not saved would be lost.")
                });
                d.accepted.connect(() => root.leaveFar(place, true));
                d.open();
            } else if (r.error) {
                toast.show(root.capital(r.error) + ".", true);
            } else {
                toast.show(place.phone ? Translation.tr("You can now unplug “%1”").arg(place.name) : Translation.tr("“%1” disconnected").arg(place.name), false);
            }
        });
    }

    function forgetServer(server) {
        const d = askComponent.createObject(root, {
            title: Translation.tr("Remove “%1” from the list?").arg(server.name), action: Translation.tr("Remove"),
            text: Translation.tr("Its password is also removed from the keyring. The files on the server are not touched.")
        });
        d.accepted.connect(() => {
            root.tabs.filter(t => server.uri && (t.uri === server.uri || t.uri.startsWith(server.uri + "/"))).forEach(t => t.go(FilesEngine.home, null));
            root.askEngine({ do: "forget-server", server: server.id });
        });
        d.open();
    }

    /** What the tab was looking at is no longer connected. */
    function reconnect(t) {
        const was = p => !p.uri && FilesEngine.lastPlaces[p.id] && (t.uri + "/").startsWith(FilesEngine.lastPlaces[p.id] + "/");
        const server = FilesEngine.servers.find(was), phone = FilesEngine.phones.find(was);
        if (server) root.openServer(server, () => t.load());
        else if (phone) root.openPhone(phone, () => t.load());
        else t.load();
    }

    function driveAction(what, drive, password) {
        if (drive.connect) {
            root.connectDialog({});
            return;
        }
        if (drive.server || drive.phone) {
            if (what === "leave") root.leaveFar(drive, false);
            else if (drive.phone) root.openPhone(drive);
            else root.openServer(drive);
            return;
        }
        const request = { do: "drives", what: what === "open" ? (drive.locked ? "unlock" : "mount") : what, drive: drive.id, password: password ?? "" };
        if (drive.locked && what === "open" && !password) {
            const d = askComponent.createObject(root, {
                title: Translation.tr("Unlock the disk"), text: Translation.tr("Write its password to see what it has."), action: Translation.tr("Unlock"), password: true
            });
            d.accepted.connect(text => root.driveAction(what, drive, text));
            d.open();
            return;
        }
        // Nobody can stay inside while it is taken out
        if (what !== "open") root.tabs.filter(t => t.uri === drive.uri || t.uri.startsWith(drive.uri + "/")).forEach(t => t.go(FilesEngine.home, null));
        if (what === "eject") toast.show(Translation.tr("Finishing writing to “%1”…").arg(sidebar.driveName(drive)), false);
        FilesEngine.ask(request, r => {
            if (r.error !== undefined) {
                toast.shown = false;
                if (r.error !== "") toast.show(root.capital(r.error) + ".", true);
            } else if (what === "open") {
                root.tab.go(r.uri, null);
            } else {
                toast.show(what === "eject" ? Translation.tr("You can now unplug “%1”").arg(sidebar.driveName(drive)) : Translation.tr("“%1” unmounted").arg(sidebar.driveName(drive)), false);
            }
        });
    }

    function zoom(steps) {
        if (root.prefs.view === "grid") FilesEngine.set("gridSize", Math.max(48, Math.min(256, root.prefs.gridSize + steps * 16)));
        else FilesEngine.set("listSize", Math.max(20, Math.min(64, root.prefs.listSize + steps * 4)));
    }

    function toggleFilter() {
        if (root.tab.filtering) {
            filterField.forceActiveFocus();
            filterField.selectAll();
        } else {
            root.tab.filtering = true;
            filterField.forceActiveFocus();
        }
    }

    // Menus

    function sortMenu() {
        const t = root.tab;
        const by = (key, text) => ({ text: text, checked: t.by === key, run: () => t.sort(key, t.by === key ? t.desc : key === "size" || key === "date" || key === "deleted") });
        const list = [by("name", Translation.tr("Name")), by("size", Translation.tr("Size")), by("type", Translation.tr("Type")), by("date", Translation.tr("Modified"))];
        if (t.isTrash) list.push(by("deleted", Translation.tr("Deleted")), by("place", Translation.tr("Original location")));
        if (t.searching || t.isRecent) list.push(by("place", Translation.tr("Folder")));
        return [...list, null, { text: Translation.tr("Descending"), checked: t.desc, run: () => t.sort(t.by, !t.desc) }];
    }

    function mainMenu() {
        const t = root.tab;
        const grid = root.prefs.view === "grid";
        const places = [...sidebar.places, ...FilesEngine.favorites].map(p => ({ text: p.name, icon: p.icon, run: () => t.go(p.uri, null) }));
        const drives = FilesEngine.drives.map(d => ({ text: sidebar.driveName(d), icon: d.icon, run: () => d.uri ? t.go(d.uri, null) : root.driveAction("open", d) }));
        const far = [...FilesEngine.phones.map(p => Object.assign({ phone: true }, p)), ...FilesEngine.servers.map(s => Object.assign({ server: true }, s)),
            ...sidebar.found.map(s => Object.assign({ server: true, found: true }, s))]
            .map(p => ({ text: p.name, icon: FilesEngine.farIcon(p), run: () => p.uri ? t.go(p.start || p.uri, null) : root.driveAction("open", p) }));
        return [
            !root.roomForPlaces && { text: Translation.tr("Places"), icon: "folder_open", items: [...places, null, ...drives, null, ...far,
                { text: Translation.tr("Connect to a server…"), icon: "add_link", run: () => root.connectDialog({}) }] },
            root.tight && { text: grid ? Translation.tr("See as a list") : Translation.tr("See as tiles"), icon: grid ? "view_list" : "grid_view", keys: grid ? "Ctrl+2" : "Ctrl+1", run: () => FilesEngine.set("view", grid ? "list" : "grid") },
            !root.roomForPlaces && null,
            { text: Translation.tr("New window"), icon: "open_in_new", keys: "Ctrl+N", run: root.newWindow },
            { text: Translation.tr("New tab"), icon: "tab", keys: "Ctrl+T", run: () => root.addTab(t.uri) },
            null,
            { text: Translation.tr("Undo"), icon: "undo", keys: "Ctrl+Z", enabled: FilesEngine.undoKind !== "", run: root.undo },
            { text: Translation.tr("Redo"), icon: "redo", keys: "Ctrl+Y", enabled: FilesEngine.redoKind !== "", run: root.redo },
            null,
            { text: Translation.tr("Sort by"), icon: "sort", items: root.sortMenu() },
            { text: Translation.tr("Show hidden files"), icon: "visibility", checked: root.prefs.hidden, keys: "Ctrl+H", run: () => FilesEngine.set("hidden", !root.prefs.hidden) },
            { text: Translation.tr("Select all"), icon: "select_all", keys: "Ctrl+A", run: () => t.selectAll() },
            null,
            { text: Translation.tr("Reload"), icon: "refresh", keys: "F5", run: () => t.reload() },
            { text: Translation.tr("Keyboard shortcuts"), icon: "keyboard", keys: "F1", run: root.showKeys }
        ];
    }

    function newItems() {
        const files = FilesEngine.templates.map(f => ({ text: f.name.replace(/\.[^.]+$/, ""), icon: "draft", run: () => root.create("mkfile", f.name, f.uri) }));
        return [
            { text: Translation.tr("Text document"), icon: "notes", run: () => root.create("mkfile", Translation.tr("New document") + ".txt") },
            { text: Translation.tr("Empty file"), icon: "draft", run: () => root.create("mkfile", Translation.tr("New file")) },
            ...(files.length > 0 ? [null, ...files] : [])
        ];
    }

    function folderMenu() {
        const t = root.tab;
        if (t.isTrash) return [
            { text: Translation.tr("Empty trash"), icon: "delete_forever", danger: true, enabled: t.total > 0, run: root.emptyTrash },
            null, { text: Translation.tr("Sort by"), icon: "sort", items: root.sortMenu() }, { text: Translation.tr("Select all"), icon: "select_all", keys: "Ctrl+A", run: () => t.selectAll() }
        ];
        if (!t.isFolder) return [{ text: Translation.tr("Sort by"), icon: "sort", items: root.sortMenu() }, { text: Translation.tr("Reload"), icon: "refresh", keys: "F5", run: () => t.reload() }];
        return [
            { text: Translation.tr("New folder"), icon: "create_new_folder", keys: "Ctrl+Shift+N", enabled: t.canWrite, run: () => root.create("mkdir", Translation.tr("New folder")) },
            { text: Translation.tr("New document"), icon: "note_add", items: t.canWrite ? root.newItems() : [] },
            null,
            { text: Translation.tr("Paste"), icon: "content_paste", keys: "Ctrl+V", enabled: root.canPaste && t.canWrite, run: () => root.paste(t.uri) },
            { text: Translation.tr("Select all"), icon: "select_all", keys: "Ctrl+A", enabled: t.order.length > 0, run: () => t.selectAll() },
            null,
            { text: Translation.tr("Sort by"), icon: "sort", items: root.sortMenu() },
            { text: Translation.tr("Show hidden files"), icon: "visibility", checked: root.prefs.hidden, keys: "Ctrl+H", run: () => FilesEngine.set("hidden", !root.prefs.hidden) },
            null,
            { text: Translation.tr("Open a terminal here"), icon: "terminal", keys: "F4", run: root.terminal },
            FilesEngine.settings.favorites.includes(t.uri) ? undefined : { text: Translation.tr("Add to favorites"), icon: "star", run: () => FilesEngine.addFavorites([t.uri]) },
            { text: Translation.tr("Copy path"), icon: "link", run: () => root.copyPath([t.uri]) },
            null,
            { text: Translation.tr("Properties"), icon: "info", keys: "Alt+" + Translation.tr("Enter"), run: () => root.showProperties([root.folderRow()]) }
        ];
    }

    function itemsMenu(rows, programs) {
        const t = root.tab, uris = rows.map(r => r.u);
        const one = rows.length === 1 ? rows[0] : null;
        const files = rows.filter(r => !r.d);
        if (t.isTrash) return [
            { text: Translation.tr("Restore"), icon: "restore_from_trash", run: () => root.run("restore", { uris: uris }) },
            null,
            { text: Translation.tr("Delete permanently"), icon: "delete_forever", danger: true, keys: Translation.tr("Del"), run: () => root.deleteForever(rows) },
            null,
            { text: Translation.tr("Properties"), icon: "info", keys: "Alt+" + Translation.tr("Enter"), run: () => root.showProperties(rows) }
        ];
        const best = (programs?.best ?? []).slice(0, 6);
        const archives = files.length === rows.length && rows.every(r => r.k === "archive" && !/\.(gz|xz|bz2|zst)$/i.test(r.n) || /\.(tar\.\w+|tgz|txz|tzst|tbz2)$/i.test(r.n) || r.n.toLowerCase().endsWith(".iso"));
        const writable = t.canWrite || t.isRecent || t.searching;
        return [
            { text: files.length === rows.length && best.length > 0 ? Translation.tr("Open with %1").arg(best[0].name) : Translation.tr("Open"),
              icon: "open_in_full", keys: Translation.tr("Enter"), run: () => root.activate(rows, false) },
            files.length === 0 ? { text: Translation.tr("Open in a new tab"), icon: "tab", run: () => root.activate(rows, true) } : undefined,
            files.length === rows.length ? { text: Translation.tr("Open with"), icon: "apps", items: [
                ...best.slice(1).map(p => ({ text: p.name, image: p.icon || "application-x-executable", run: () => root.openIn(uris, p.id) })),
                ...(best.length > 1 ? [null] : []),
                { text: Translation.tr("Another program…"), icon: "more_horiz", run: () => root.openWith(rows) }
            ] } : undefined,
            one && one.x && (one.k === "exec" || /\/x-(shellscript|csh|python3?|perl|ruby)$/.test(one.m) || one.n.endsWith(".AppImage")) ? { text: Translation.tr("Run"), icon: "play_arrow", run: () => root.askEngine({ do: "run", uri: one.u }) } : undefined,
            t.isRecent || t.searching ? { text: Translation.tr("Show in its folder"), icon: "folder_open", run: () => t.go(one.u.slice(0, one.u.lastIndexOf("/")) || "file:///", [one.u]), enabled: one !== null } : undefined,
            null,
            { text: Translation.tr("Cut"), icon: "content_cut", keys: "Ctrl+X", enabled: writable, run: () => FilesEngine.copy(uris, true) },
            { text: Translation.tr("Copy"), icon: "content_copy", keys: "Ctrl+C", run: () => FilesEngine.copy(uris, false) },
            one?.d && root.canPaste ? { text: Translation.tr("Paste inside"), icon: "content_paste", run: () => root.paste(one.u) } : undefined,
            t.isFolder && !t.searching ? { text: Translation.tr("Duplicate"), icon: "file_copy", keys: "Ctrl+D", enabled: writable, run: () => root.run("duplicate", { uris: uris }) } : undefined,
            { text: rows.length === 1 ? Translation.tr("Rename") : Translation.tr("Rename several…"), icon: "edit", keys: "F2", enabled: writable, run: () => root.rename(rows) },
            null,
            archives ? { text: Translation.tr("Extract here"), icon: "unarchive", enabled: t.canWrite, run: () => root.extract(rows, t.uri) } : undefined,
            !t.isRecent ? { text: Translation.tr("Compress…"), icon: "folder_zip", enabled: t.canWrite && !t.searching, run: () => root.compress(rows) } : undefined,
            one && (one.k === "image" || one.k === "video") ? { text: Translation.tr("Set as wallpaper"), icon: "wallpaper", run: () => root.askEngine({ do: "wallpaper", uri: one.u }) } : undefined,
            one?.d ? { text: Translation.tr("Open a terminal here"), icon: "terminal", run: () => root.askEngine({ do: "terminal", uri: one.u }) } : undefined,
            files.length === 0 && uris.some(u => !root.prefs.favorites.includes(u)) ? { text: Translation.tr("Add to favorites"), icon: "star", run: () => FilesEngine.addFavorites(uris) } : undefined,
            { text: Translation.tr("Copy path"), icon: "link", keys: "Ctrl+Shift+C", run: () => root.copyPath(uris) },
            null,
            { text: Translation.tr("Move to trash"), icon: "delete", keys: Translation.tr("Del"), danger: true, enabled: writable, run: () => root.trash(uris) },
            null,
            { text: Translation.tr("Properties"), icon: "info", keys: "Alt+" + Translation.tr("Enter"), run: () => root.showProperties(rows) }
        ];
    }

    function askEngine(request) {
        FilesEngine.ask(request, r => {
            if (r.error) toast.show(root.capital(r.error) + ".", true);
        });
    }

    function terminal() {
        if (root.tab.isFolder) root.askEngine({ do: "terminal", uri: root.tab.uri });
    }

    function newWindow() {
        Quickshell.execDetached(["liminal", "files", "open", root.tab.uri]);
    }

    function showMenu(rows, x, y) {
        // Without this, «Pegar» and the programs would be those of before
        root.checkClipboard(() => {
            if (rows.length === 0) {
                menu.show(root.folderMenu(), view, x, y);
            } else if (rows.every(r => !r.d) && !root.tab.isTrash) {
                FilesEngine.ask({ do: "programs", uris: rows.map(r => r.u) }, p => menu.show(root.itemsMenu(rows, p), view, x, y));
            } else {
                menu.show(root.itemsMenu(rows, null), view, x, y);
            }
        });
    }

    function placeMenu(p, x, y) {
        const items = [];
        if (p.uri) items.push({ text: Translation.tr("Open in a new tab"), icon: "tab", run: () => root.addTab(p.start || p.uri) });
        if (p.trash) items.push({ text: Translation.tr("Empty trash"), icon: "delete_forever", danger: true, enabled: FilesEngine.trashFull, run: root.emptyTrash });
        if (p.favorite) {
            const list = root.prefs.favorites, i = list.indexOf(p.uri);
            const swap = to => {
                const next = [...list];
                [next[i], next[to]] = [next[to], next[i]];
                FilesEngine.setFavorites(next);
            };
            items.push(null, { text: Translation.tr("Move up"), icon: "arrow_upward", enabled: i > 0, run: () => swap(i - 1) },
                { text: Translation.tr("Move down"), icon: "arrow_downward", enabled: i < list.length - 1, run: () => swap(i + 1) },
                { text: Translation.tr("Remove from favorites"), icon: "star", run: () => FilesEngine.setFavorites(list.filter(u => u !== p.uri)) });
        }
        if (p.drive && !p.system) {
            if (!p.uri) items.push({ text: p.locked ? Translation.tr("Unlock") : Translation.tr("Mount"), icon: p.locked ? "lock_open" : "hard_drive", run: () => root.driveAction("open", p) });
            else items.push({ text: Translation.tr("Unmount"), icon: "eject", run: () => root.driveAction("unmount", p) });
            if (p.removable) items.push({ text: Translation.tr("Eject safely"), icon: "eject", run: () => root.driveAction("eject", p) });
        }
        if (p.server || p.phone) {
            if (!p.uri) items.push({ text: p.phone ? Translation.tr("Open") : Translation.tr("Connect"), icon: "link", run: () => root.driveAction("open", p) });
            else items.push({ text: p.phone ? Translation.tr("Eject safely") : Translation.tr("Disconnect"), icon: "eject", run: () => root.driveAction("leave", p) });
            if (p.server && !p.found) items.push({ text: Translation.tr("Remove from the list"), icon: "playlist_remove", enabled: p.saved, run: () => root.forgetServer(p) });
        }
        if (p.uri?.startsWith("file:")) items.push(null, { text: Translation.tr("Properties"), icon: "info",
            run: () => root.showProperties([{ n: p.drive ? sidebar.driveName(p) : p.name, u: p.uri, d: true, k: "folder", s: 0, t: 0 }]) });
        menu.show(items, sidebar, x, y);
    }

    function showKeys() {
        keysComponent.createObject(root).open();
    }

    FilesMenu { id: menu }

    Component { id: askComponent; AskDialog {} }
    Component { id: connectComponent; ConnectDialog {} }
    Component { id: openWithComponent; OpenWithDialog {} }
    Component { id: renameComponent; RenameDialog {} }
    Component { id: compressComponent; CompressDialog {} }
    Component { id: propertiesComponent; PropertiesDialog {} }
    Component { id: conflictComponent; ConflictDialog {} }
    Component { id: keysComponent; KeysDialog {} }

    // Questions of the tasks, one at a time
    property var questionDialog: null
    readonly property var question: FilesEngine.asking.find(q => {
        const owner = FilesEngine.jobs.find(j => j.id === q.job)?.window;
        return owner === root || !owner;
    }) ?? null
    onQuestionChanged: Qt.callLater(root.showQuestion)
    function showQuestion() {
        // By number: when passed to the dialog, the object becomes another one
        const same = (a, b) => a?.job === b?.job && a?.q === b?.q;
        const old = root.questionDialog;
        if (old && root.question && old.opened && same(old.question, root.question)) return;
        if (old) {
            old.answered = true;
            old.close();
            root.questionDialog = null;
        }
        if (!root.question) return;
        root.questionDialog = conflictComponent.createObject(root, { question: root.question });
        root.questionDialog.open();
    }

    // Shortcuts that work wherever the focus is

    component Key: Shortcut {
        required property var run
        context: Qt.WindowShortcut
        onActivated: run()
    }
    Key { sequences: ["Ctrl+T"]; run: () => root.addTab(root.tab.uri) }
    Key { sequences: ["Ctrl+W"]; run: () => root.closeTab(root.current) }
    Key { sequences: ["Ctrl+Shift+T"]; run: () => {
        if (root.closedTabs.length === 0) return;
        const uri = root.closedTabs[root.closedTabs.length - 1];
        root.closedTabs = root.closedTabs.slice(0, -1);
        root.addTab(uri);
    } }
    Key { sequences: ["Ctrl+Q"]; run: () => root.close() }
    Key { sequences: ["Ctrl+N"]; run: root.newWindow }
    Key { sequences: ["Ctrl+Tab", "Ctrl+PgDown"]; run: () => root.current = (root.current + 1) % root.tabs.length }
    Key { sequences: ["Ctrl+Shift+Tab", "Ctrl+PgUp"]; run: () => root.current = (root.current + root.tabs.length - 1) % root.tabs.length }
    Key { sequences: ["Ctrl+L", "F6"]; run: () => pathBar.edit() }
    Key { sequences: ["Ctrl+F"]; run: root.toggleFilter }
    Key { sequences: ["Alt+Left", "Back"]; run: () => root.tab.goBack() }
    Key { sequences: ["Alt+Right", "Forward"]; run: () => root.tab.goForward() }
    Key { sequences: ["Alt+Up"]; run: () => root.tab.goUp() }
    Key { sequences: ["Alt+Home"]; run: () => root.tab.go(FilesEngine.home, null) }
    Key { sequences: ["F5", "Ctrl+R"]; run: () => root.tab.reload() }
    Key { sequences: ["Ctrl+H"]; run: () => FilesEngine.set("hidden", !root.prefs.hidden) }
    Key { sequences: ["Ctrl+1"]; run: () => FilesEngine.set("view", "grid") }
    Key { sequences: ["Ctrl+2"]; run: () => FilesEngine.set("view", "list") }
    Key { sequences: ["Ctrl++", "Ctrl+="]; run: () => root.zoom(1) }
    Key { sequences: ["Ctrl+-"]; run: () => root.zoom(-1) }
    Key { sequences: ["Ctrl+0"]; run: () => FilesEngine.set(root.prefs.view === "grid" ? "gridSize" : "listSize", root.prefs.view === "grid" ? 104 : 28) }
    Key { sequences: ["F1"]; run: root.showKeys }
    Key { sequences: ["F4"]; run: root.terminal }
    Key { sequences: ["F3"]; run: () => FilesEngine.set("preview", !root.prefs.preview) }

    // Shortcuts on the files, which must not steal the keys of a text field
    function viewKey(event) {
        const t = root.tab, rows = t.selectedRows(), uris = rows.map(r => r.u);
        const ctrl = event.modifiers & Qt.ControlModifier, shift = event.modifiers & Qt.ShiftModifier, alt = event.modifiers & Qt.AltModifier;
        const canMove = t.canWrite || t.isRecent || t.searching;
        event.accepted = true;
        switch (event.key) {
        case Qt.Key_Return: case Qt.Key_Enter:
            if (alt) root.showProperties(rows.length > 0 ? rows : t.isFolder ? [root.folderRow()] : []);
            else if (rows.length > 0) root.activate(rows, ctrl);
            return;
        case Qt.Key_Backspace: t.back.length > 0 && !t.isFolder ? t.goBack() : t.goUp(); return;
        case Qt.Key_Delete:
            if (t.isTrash || shift) root.deleteForever(rows);
            else if (canMove) root.trash(uris);
            return;
        case Qt.Key_F2: if (canMove && !t.isTrash) root.rename(rows); return;
        case Qt.Key_Menu: case Qt.Key_F10: {
            if (event.key === Qt.Key_F10 && !shift) break;
            const item = rows.length > 0 ? view.view.itemAtIndex(t.current) : null;
            const p = item ? item.mapToItem(view, item.width / 2, item.height / 2) : Qt.point(40, 40);
            root.showMenu(rows, p.x, p.y);
            return;
        }
        case Qt.Key_Escape:
            if (t.filtering) t.closeFilter();
            else if (FilesEngine.cut.size > 0) FilesEngine.copy(FilesEngine.cut.list, false);
            else t.clearSelection();
            return;
        }
        if (ctrl) switch (event.key) {
        case Qt.Key_A: shift ? t.clearSelection() : t.selectAll(); return;
        case Qt.Key_I: t.invert(); return;
        case Qt.Key_C:
            if (rows.length === 0) return;
            if (shift) root.copyPath(uris);
            else if (!t.isTrash) FilesEngine.copy(uris, false);
            return;
        case Qt.Key_X: if (rows.length > 0 && canMove) FilesEngine.copy(uris, true); return;
        case Qt.Key_V: if (t.canWrite) root.paste(t.uri); return;
        case Qt.Key_D: if (rows.length > 0 && t.canWrite && !t.searching) root.run("duplicate", { uris: uris }); return;
        case Qt.Key_Z: shift ? root.redo() : root.undo(); return;
        case Qt.Key_Y: root.redo(); return;
        case Qt.Key_N:
            if (shift && t.canWrite) root.create("mkdir", Translation.tr("New folder"));
            return;
        }
        event.accepted = false;
    }

    // Drawing

    RowLayout {
        anchors.fill: parent
        anchors.margins: 8
        spacing: 8

        ColumnLayout {
            id: sideColumn
            visible: root.roomForPlaces
            Layout.fillHeight: true
            Layout.preferredWidth: root.prefs.sidebar
            Layout.maximumWidth: root.prefs.sidebar
            spacing: 6
            RowLayout {
                Layout.leftMargin: 14
                Layout.preferredHeight: 38
                spacing: 10
                FileIcon {
                    size: 26
                    kind: "folder"
                }
                StyledText {
                    text: Translation.tr("Files")
                    color: Appearance.colors.colOnLayer0
                    font {
                        family: Appearance.font.family.title
                        pixelSize: Appearance.font.pixelSize.larger
                        variableAxes: Appearance.font.variableAxes.title
                    }
                }
            }
            FilesSidebar {
                id: sidebar
                Layout.fillWidth: true
                Layout.fillHeight: true
                uri: root.tab?.uri ?? ""
                onGo: (uri, newTab) => {
                    newTab ? root.addTab(uri) : root.tab.go(uri, null);
                    view.forceActiveFocus();
                }
                onMenu: (p, x, y) => root.placeMenu(p, x, y)
                onDropped: (uris, to, ours) => root.drop(uris, to, "", ours)
                onDriveAction: (what, drive) => root.driveAction(what, drive)
            }
        }

        ColumnLayout {
            Layout.fillWidth: true
            Layout.fillHeight: true
            spacing: 6

            RowLayout { // Toolbar
                Layout.fillWidth: true
                spacing: 2
                FilesButton {
                    symbol: Translation.rightToLeft ? "arrow_forward" : "arrow_back"
                    tip: Translation.tr("Back") + "  Alt+←"
                    enabled: (root.tab?.back.length ?? 0) > 0
                    onClicked: root.tab.goBack()
                }
                FilesButton {
                    symbol: Translation.rightToLeft ? "arrow_back" : "arrow_forward"
                    tip: Translation.tr("Forward") + "  Alt+→"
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
                    onGo: (uri, newTab) => newTab ? root.addTab(uri) : root.tab.go(uri, uri.length < root.tab.uri.length ? [root.childToward(uri)] : null)
                    onDropped: (uris, to, ours) => root.drop(uris, to, "", ours)
                    onFinished: view.forceActiveFocus()
                }
                FilesButton {
                    symbol: "search"
                    tip: Translation.tr("Filter and search") + "  Ctrl+F"
                    toggled: root.tab?.filtering ?? false
                    onClicked: root.tab.filtering ? root.tab.closeFilter() : root.toggleFilter()
                }
                FilesButton {
                    visible: !root.tight
                    symbol: root.prefs.view === "grid" ? "view_list" : "grid_view"
                    tip: root.prefs.view === "grid" ? Translation.tr("See as a list") + "  Ctrl+2" : Translation.tr("See as tiles") + "  Ctrl+1"
                    onClicked: FilesEngine.set("view", root.prefs.view === "grid" ? "list" : "grid")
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
                    onClicked: menu.show(root.mainMenu(), moreButton, moreButton.width - 260, moreButton.height + 6)
                }
                FilesButton {
                    visible: Config.options?.windows.showTitlebar ?? true
                    symbol: "close"
                    tip: Translation.tr("Close")
                    onClicked: root.close()
                }
            }

            FilesTabBar {
                visible: root.tabs.length > 1
                Layout.fillWidth: true
                tabs: root.tabs
                current: root.current
                onChoose: index => root.current = index
                onCloseTab: index => root.closeTab(index)
                onAdd: root.addTab(root.tab.uri)
                onDropped: (uris, to, ours) => root.drop(uris, to, "", ours)
            }

            RowLayout {
                Layout.fillWidth: true
                Layout.fillHeight: true
                spacing: 8

                Rectangle {
                    id: content
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    radius: Appearance.rounding.normal
                    color: Appearance.colors.colLayer1

                    ColumnLayout {
                        anchors.fill: parent
                        spacing: 0

                        RowLayout { // Filter
                            visible: root.tab?.filtering ?? false
                            Layout.fillWidth: true
                            Layout.margins: 10
                            Layout.bottomMargin: 4
                            spacing: 8
                            FilesField {
                                id: filterField
                                Layout.fillWidth: true
                                placeholderText: root.tab?.deep ? Translation.tr("Search here and in the subfolders") : Translation.tr("Filter this folder")
                                leftPadding: Translation.rightToLeft ? 12 : 40
                                rightPadding: Translation.rightToLeft ? 40 : 12
                                onTextEdited: root.tab.setFilter(text, root.tab.deep)
                                onAccepted: {
                                    if (root.tab.order.length === 0) return;
                                    if (root.tab.selection.size === 0) root.tab.selectOnly(0);
                                    const only = root.tab.order.length === 1 && !root.tab.loading ? root.tab.selectedRows() : [];
                                    view.byKeyboard = true;
                                    view.forceActiveFocus();
                                    if (only.length === 1) root.activate(only, false);
                                }
                                Keys.onEscapePressed: {
                                    root.tab.closeFilter();
                                    view.forceActiveFocus();
                                }
                                Keys.onDownPressed: {
                                    if (root.tab.order.length === 0) return;
                                    if (root.tab.selection.size === 0) root.tab.selectOnly(0);
                                    view.byKeyboard = true;
                                    view.forceActiveFocus();
                                }
                                MaterialSymbol {
                                    anchors { left: parent.left; leftMargin: 12; verticalCenter: parent.verticalCenter }
                                    text: "search"
                                    iconSize: 20
                                    color: Appearance.colors.colSubtext
                                }
                                Connections {
                                    target: root.tab
                                    function onFilterChanged() {
                                        if (filterField.text !== root.tab.filter) filterField.text = root.tab.filter;
                                    }
                                }
                                Connections {
                                    target: root
                                    function onTabChanged() {
                                        filterField.text = root.tab?.filter ?? "";
                                    }
                                }
                            }
                            Row {
                                visible: root.tab?.isFolder ?? false
                                spacing: 2
                                SelectionGroupButton {
                                    leftmost: true
                                    buttonText: Translation.tr("This folder")
                                    toggled: !(root.tab?.deep ?? false)
                                    onClicked: {
                                        root.tab.setFilter(root.tab.filter, false);
                                        filterField.forceActiveFocus();
                                    }
                                }
                                SelectionGroupButton {
                                    rightmost: true
                                    buttonText: Translation.tr("Subfolders too")
                                    toggled: root.tab?.deep ?? false
                                    onClicked: {
                                        root.tab.setFilter(root.tab.filter, true);
                                        filterField.forceActiveFocus();
                                    }
                                }
                            }
                            FilesButton {
                                symbol: "close"
                                tip: Translation.tr("Close") + "  Esc"
                                onClicked: {
                                    root.tab.closeFilter();
                                    view.forceActiveFocus();
                                }
                            }
                        }

                        RowLayout { // What can be done with the trash
                            visible: (root.tab?.isTrash ?? false) && root.tab.total > 0
                            Layout.fillWidth: true
                            Layout.margins: 10
                            Layout.leftMargin: 20
                            Layout.bottomMargin: 2
                            spacing: 4
                            StyledText {
                                Layout.fillWidth: true
                                elide: Text.ElideRight
                                text: Translation.tr("What you delete stays here until you empty it")
                                color: Appearance.colors.colSubtext
                            }
                            FilesDialogButton {
                                enabled: (root.tab?.selection.size ?? 0) > 0
                                buttonText: Translation.tr("Restore")
                                onClicked: root.run("restore", { uris: root.tab.selectedRows().map(r => r.u) })
                            }
                            FilesDialogButton {
                                danger: true
                                buttonText: Translation.tr("Empty trash")
                                onClicked: root.emptyTrash()
                            }
                        }

                        FilesView {
                            id: view
                            Layout.fillWidth: true
                            Layout.fillHeight: true
                            Layout.topMargin: grid ? 6 : 0
                            tab: root.tab
                            onActivate: (rows, newTab) => root.activate(rows, newTab)
                            onMenu: (rows, x, y) => root.showMenu(rows, x, y)
                            onRenameTo: (row, name) => root.run("rename", { pairs: [{ u: row.u, n: name }] })
                            onDropped: (uris, to, action, ours) => root.drop(uris, to, action, ours)
                            onZoom: steps => root.zoom(steps)
                            onReconnect: root.reconnect(root.tab)
                            onGiveUp: root.tab.back.length > 0 ? root.tab.goBack() : root.tab.go(FilesEngine.home, null)
                            onTyped: text => {
                                root.tab.filtering = true;
                                root.tab.setFilter(root.tab.filter + text, root.tab.deep);
                                filterField.forceActiveFocus();
                            }
                            Keys.onPressed: event => root.viewKey(event)
                        }

                        RowLayout { // Status
                            Layout.fillWidth: true
                            Layout.leftMargin: 18
                            Layout.rightMargin: 14
                            Layout.preferredHeight: 34
                            spacing: 14
                            StyledText {
                                Layout.fillWidth: true
                                elide: Text.ElideRight
                                font.pixelSize: Appearance.font.pixelSize.smallie
                                font.family: Appearance.font.family.main
                                color: Appearance.colors.colSubtext
                                text: {
                                    const t = root.tab;
                                    if (!t || t.error !== "") return "";
                                    const n = t.selection.size;
                                    if (n > 0) {
                                        const files = t.selected.filter(r => !r.d);
                                        const size = files.length > 0 ? "  ·  " + FilesEngine.size(files.reduce((s, r) => s + r.s, 0)) : "";
                                        return (n === 1 ? Translation.tr("1 selected") : Translation.tr("%1 selected").arg(n.toLocaleString(Qt.locale(), "f", 0))) + size;
                                    }
                                    if (t.loading) return t.searching ? Translation.tr("Searching…  %1").arg(FilesEngine.count(t.order.length)) : t.order.length > 0 ? Translation.tr("Loading…") : "";
                                    const hidden = !root.prefs.hidden && t.filter === "" ? t.total - t.order.length : 0;
                                    return FilesEngine.count(t.order.length) + (hidden > 0 ? "  ·  " + (hidden === 1 ? Translation.tr("1 hidden") : Translation.tr("%1 hidden").arg(hidden)) : "");
                                }
                            }
                            StyledText {
                                visible: (root.tab?.head.total ?? 0) > 0 && content.width > 420
                                text: visible ? Translation.tr("%1 free").arg(FilesEngine.size(root.free)) : ""
                                font.pixelSize: Appearance.font.pixelSize.smallie
                                font.family: Appearance.font.family.main
                                color: Appearance.colors.colSubtext
                            }
                            FilesZoom {
                                visible: content.width > 420
                                implicitWidth: 110
                                from: root.prefs.view === "grid" ? 48 : 20
                                to: root.prefs.view === "grid" ? 256 : 64
                                stepSize: root.prefs.view === "grid" ? 8 : 2
                                value: root.prefs.view === "grid" ? root.prefs.gridSize : root.prefs.listSize
                                onMoved: FilesEngine.set(root.prefs.view === "grid" ? "gridSize" : "listSize", value)
                            }
                        }
                    }

                    FilesToast {
                        id: toast
                        anchors.horizontalCenter: parent.horizontalCenter
                        anchors.bottom: parent.bottom
                        anchors.bottomMargin: 44
                    }
                    FilesJobs {
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        anchors.rightMargin: 14
                        anchors.bottomMargin: toast.shown ? 104 : 44
                        width: Math.min(380, parent.width - 28)
                    }
                }

                Loader {
                    active: root.prefs.preview && root.roomForPreview && root.tab !== null
                    visible: active
                    Layout.preferredWidth: 288
                    Layout.fillHeight: true
                    sourceComponent: FilesPreview {
                        tab: root.tab
                        onOpenIt: rows => root.activate(rows, false)
                    }
                }
            }
        }
    }

    /** The folder inside `uri` through which one arrives where one is. */
    function childToward(uri) {
        const start = uri.endsWith("/") ? uri : uri + "/";
        const rest = root.tab.uri.slice(start.length).split("/")[0];
        return start + rest;
    }
}
