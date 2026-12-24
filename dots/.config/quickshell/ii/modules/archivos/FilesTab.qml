import QtQuick
import "ids.js" as Ids
import qs.services
import qs.modules.common

/**
 * An open folder: its files, in which order, which are selected and where one has been.
 */
QtObject {
    id: root

    required property int viewId
    property string uri: ""
    property var head: ({})
    property var back: []
    property var forward: []

    property bool loading: true
    property string error: ""
    // Files by number, and the numbers of those that are seen, in order
    property var rows: Ids.table()
    property var order: []
    property int total: 0
    property int rowsRevision: 0

    property var selection: Ids.ids([])
    property int selectionRevision: 0
    property int current: -1
    property int anchor: -1
    property int renaming: -1

    property string filter: ""
    property bool filtering: false
    property bool deep: false // Also inside the subfolders
    property int turn: 0
    property string by: FilesEngine.settings.by
    property bool desc: FilesEngine.settings.desc

    // For the dialog to choose files: what the program accepts ({ globs, types, dirs }), and whether only one can be chosen
    property var accept: ({})
    property bool single: false
    onAcceptChanged: resort()

    readonly property bool isTrash: uri.startsWith("trash:")
    readonly property bool isRecent: uri.startsWith("recent:")
    readonly property bool isFolder: uri.startsWith("file:")
    readonly property bool isFar: FilesEngine.isFar(uri)
    readonly property var farPlace: FilesEngine.farPlace(uri)
    property bool wasLost: false
    onFarPlaceChanged: {
        if (farPlace) {
            if (wasLost && error !== "") load();
            wasLost = false;
        } else if (isFar) {
            wasLost = true;
            // So that it says it, instead of showing files that can't be opened
            if (error === "" && !loading) load();
        }
    }
    readonly property bool searching: deep && filter.trim() !== "" && isFolder
    readonly property bool canWrite: isFolder && (head.writable ?? false) && !(head.trashed ?? false)
    readonly property string title: isTrash ? Translation.tr("Trash") : isRecent ? Translation.tr("Recent")
        : (head.home ?? uri === FilesEngine.home) ? Translation.tr("Home") : farPlace?.uri === uri ? farPlace.name : (head.name ?? "")

    // Addresses to select as soon as they appear, and whether to start renaming them
    property var expected: null
    property bool renameExpected: false
    // Where each folder was left
    property var places: ({})
    property real scroll: 0

    signal reveal(int index)
    signal restoreScroll(real y)

    Component.onCompleted: FilesEngine.tabs[viewId] = root

    function close() {
        delete FilesEngine.tabs[viewId];
        FilesEngine.send({ do: "close-view", view: viewId });
    }

    // Moving around

    function go(uri, select) {
        if (uri === "" || uri === root.uri && !root.error) {
            if (select) root.expect(select);
            return;
        }
        if (root.uri !== "") {
            root.remember();
            root.back = [...root.back, root.uri];
            root.forward = [];
        }
        root.enter(uri, select);
    }

    function remember() {
        root.places[root.uri] = { scroll: root.scroll, item: root.rows.get(root.order[root.current])?.u ?? "" };
    }

    function goBack() {
        if (root.back.length === 0) return;
        root.remember();
        const from = root.uri;
        root.forward = [...root.forward, from];
        const to = root.back[root.back.length - 1];
        root.back = root.back.slice(0, -1);
        root.enter(to, null);
    }

    function goForward() {
        if (root.forward.length === 0) return;
        root.remember();
        root.back = [...root.back, root.uri];
        const to = root.forward[root.forward.length - 1];
        root.forward = root.forward.slice(0, -1);
        root.enter(to, null);
    }

    readonly property string parentUri: farPlace?.uri === uri ? "" : isFolder ? (head.crumbs?.[head.crumbs.length - 2]?.u ?? "") : ""

    function goUp() {
        if (root.parentUri !== "") root.go(root.parentUri, [root.uri]);
    }

    function enter(uri, select) {
        root.uri = uri;
        root.head = {};
        root.filter = "";
        root.filtering = false;
        root.deep = false;
        if (root.isTrash) {
            root.by = "deleted";
            root.desc = true;
        } else if (root.isRecent) {
            root.by = "found";
            root.desc = false;
        } else {
            root.by = FilesEngine.settings.by;
            root.desc = FilesEngine.settings.desc;
        }
        const place = root.places[uri];
        root.expected = select ? Ids.texts(select) : null;
        root.pendingScroll = select ? -1 : (place?.scroll ?? 0);
        root.pendingItem = select ? "" : (place?.item ?? "");
        root.load();
    }

    property real pendingScroll: -1
    property string pendingItem: ""

    readonly property var sorting: ({ by: by, desc: desc, hidden: FilesEngine.settings.hidden, filter: searching ? "" : filter, accept: accept })

    function load() {
        root.turn++;
        root.rows = Ids.table();
        root.order = [];
        root.total = 0;
        root.error = "";
        root.loading = true;
        root.renaming = -1;
        root.current = -1;
        root.clearSelection();
        FilesEngine.send({ do: "open-view", view: viewId, turn: turn, uri: uri, search: searching ? filter : "", sort: sorting });
    }

    function reload() {
        if (root.error !== "" || root.loading) root.load();
        else FilesEngine.send({ do: "reload", view: viewId });
    }

    function sort(by, desc) {
        root.by = by;
        root.desc = desc;
        if (root.isFolder && !root.searching) {
            FilesEngine.set("by", by);
            FilesEngine.set("desc", desc);
        }
        root.resort();
    }

    function resort() {
        if (root.uri !== "") FilesEngine.send({ do: "sort", view: viewId, sort: sorting });
    }

    readonly property bool showHidden: FilesEngine.settings.hidden
    onShowHiddenChanged: searching ? load() : resort()

    property Timer searchTimer: Timer {
        interval: 250
        onTriggered: root.load()
    }

    function setFilter(text, deep) {
        const before = root.searching;
        root.filter = text;
        root.deep = deep;
        if (root.searching || before) {
            if (root.searching) root.by = before ? root.by : "found";
            else root.by = FilesEngine.settings.by;
            root.searchTimer.restart();
        } else {
            root.resort();
        }
    }

    function closeFilter() {
        root.filtering = false;
        if (root.filter !== "") root.setFilter("", false);
        root.deep = false;
    }

    // What the engine says

    function handle(e) {
        if (e.turn !== root.turn) return;
        switch (e.ev) {
        case "folder":
            root.head = e.head;
            break;
        case "rows":
            for (const r of e.rows) root.rows.set(r.i, Object.assign(r, root.looks(r)));
            root.rowsRevision++;
            break;
        case "removed":
            for (const id of e.ids) {
                root.rows.delete(id);
                if (root.renaming === id) root.renaming = -1;
            }
            break;
        case "order":
            root.setOrder(e.ids, e.all);
            break;
        case "listed":
            root.loading = false;
            root.error = e.error ?? "";
            root.settle();
            break;
        case "gone":
            // Of a disk that was taken out there is nothing near that says anything
            root.enter(/^file:\/\/\/run\/(media(\/[^/]+)?|user\/\d+(\/gvfs)?)$/.test(e.near) ? FilesEngine.home : e.near, null);
            break;
        }
    }

    // A thumbnail is still good until the new one arrives
    function looks(r) {
        const old = root.rows.get(r.i);
        return old && old.t === r.t ? { thumb: old.thumb, count: old.count, m: old.m, k: old.k } : {};
    }

    function setOrder(ids, all) {
        const item = root.order[root.current];
        root.order = ids;
        root.total = all;
        if (root.current >= 0) {
            const at = ids.indexOf(item);
            root.current = at >= 0 ? at : Math.min(root.current, ids.length - 1);
        }
        if (root.selection.size > 0) {
            const seen = Ids.ids(ids);
            const left = root.selection.list.filter(i => seen.has(i));
            if (left.length !== root.selection.size) root.select(left);
        }
        if (root.expected) root.settle();
    }

    function expect(uris) {
        root.expected = Ids.texts(uris);
        root.settle();
    }

    /** Selects what was waited for and goes back to where the folder was left. */
    function settle() {
        if (root.expected) {
            const found = [];
            let first = -1;
            root.order.forEach((id, i) => {
                if (!root.expected.has(root.rows.get(id)?.u)) return;
                found.push(id);
                if (first < 0) first = i;
            });
            if (found.length === 0) {
                if (!root.loading) forgetTimer.restart();
                return;
            }
            if (found.length === root.expected.size || !root.loading) {
                const rename = root.renameExpected && found.length === 1;
                root.expected = null;
                root.renameExpected = false;
                root.select(found);
                root.current = root.anchor = first;
                root.reveal(first);
                if (rename) root.renaming = found[0];
            }
            return;
        }
        if (root.loading || root.pendingScroll < 0) return;
        if (root.pendingItem !== "") root.current = root.order.findIndex(id => root.rows.get(id)?.u === root.pendingItem);
        root.restoreScroll(root.pendingScroll);
        root.pendingScroll = -1;
    }

    property Timer forgetTimer: Timer {
        interval: 3000
        onTriggered: {
            root.expected = null;
            root.renameExpected = false;
        }
    }

    // Selection

    function row(index) {
        return root.rows.get(root.order[index]) ?? null;
    }

    function select(ids) {
        root.selection = Ids.ids(root.single ? ids.slice(-1) : ids);
        root.selectionRevision++;
    }

    function clearSelection() {
        if (root.selection.size > 0) root.select([]);
    }

    function selectOnly(index) {
        root.current = root.anchor = index;
        root.select([root.order[index]]);
    }

    function toggle(index) {
        const id = root.order[index];
        root.select(root.selection.has(id) ? root.selection.list.filter(i => i !== id) : [...root.selection.list, id]);
        root.current = root.anchor = index;
    }

    /** From the last one that was clicked to this one. */
    function selectTo(index, keep) {
        if (root.single) {
            root.selectOnly(index);
            return;
        }
        const from = root.anchor < 0 ? 0 : root.anchor;
        const range = root.order.slice(Math.min(from, index), Math.max(from, index) + 1);
        root.select(keep ? root.selection.list.concat(range) : range);
        root.current = index;
    }

    function selectAll() {
        root.select(root.order);
    }

    function invert() {
        root.select(root.order.filter(i => !root.selection.has(i)));
    }

    function selectedRows() {
        // In the order they are seen
        if (root.selection.size === 0) return [];
        if (root.selection.size === 1) return root.selection.list.map(i => root.rows.get(i)).filter(r => r);
        return root.order.filter(i => root.selection.has(i)).map(i => root.rows.get(i)).filter(r => r);
    }

    readonly property var selected: (selectionRevision, rowsRevision, order, selectedRows())

    /** How many are selected, or how many there are. */
    function summary() {
        if (root.error !== "") return "";
        const n = root.selection.size;
        if (n > 0) {
            const files = root.selected.filter(r => !r.d);
            const size = files.length > 0 ? "  ·  " + FilesEngine.size(files.reduce((s, r) => s + r.s, 0)) : "";
            return (n === 1 ? Translation.tr("1 selected") : Translation.tr("%1 selected").arg(n.toLocaleString(Qt.locale(), "f", 0))) + size;
        }
        if (root.loading) return root.searching ? Translation.tr("Searching…  %1").arg(FilesEngine.count(root.order.length)) : root.order.length > 0 ? Translation.tr("Loading…") : "";
        const picky = root.accept.dirs || root.accept.globs?.length > 0 || root.accept.types?.length > 0;
        const hidden = !root.showHidden && root.filter === "" && !picky ? root.total - root.order.length : 0;
        return FilesEngine.count(root.order.length) + (hidden > 0 ? "  ·  " + (hidden === 1 ? Translation.tr("1 hidden") : Translation.tr("%1 hidden").arg(hidden)) : "");
    }
}
