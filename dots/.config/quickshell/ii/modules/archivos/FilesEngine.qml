pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick
import "ids.js" as Ids
import Quickshell
import Quickshell.Io
import qs.services
import qs.modules.common
import qs.modules.common.functions

/**
 * Talks with `liminal files serve`, which does all the work. One line of JSON for each request and each event.
 */
Singleton {
    id: root

    property bool ready: false
    property string home: ""
    property var userDirs: []
    property var templates: []
    property var formats: []
    property var drives: []
    // What is far: { id, kind, name, host, user, saved, uri, start }, without `uri` if it is not connected
    property var servers: []
    property var phones: []
    // Servers that announce themselves in this network
    property var found: []
    property bool looking: false
    property real lookedAt: 0
    // Those that have been asked to connect and have not answered yet
    property var connecting: []
    property bool trashFull: false
    property var typeNames: ({})
    property var favorites: []

    // Ongoing tasks, newest last. `asking` are the questions they are waiting for.
    property var jobs: []
    property var asking: []
    readonly property bool busy: jobs.length > 0
    property string undoKind: ""
    property string redoKind: ""

    // What is being dragged from one of our windows: { uris, dirs }
    property var dragging: null
    // Addresses that were cut and wait to be pasted, to draw them dimmed
    property var cut: Ids.texts([])

    readonly property var defaultPrefs: ({
        view: "grid", gridSize: 104, listSize: 28, by: "name", desc: false, hidden: false,
        preview: false, sidebar: 216, favorites: []
    })
    property var settings: Object.assign({}, defaultPrefs)

    signal looked(string uri, var data)
    signal finished(var result)
    signal measured(var data)
    signal filesCopied()

    property int nextId: 1
    property var waiting: ({})
    property var tabs: ({})

    function send(request) {
        engine.write(JSON.stringify(request) + "\n");
    }

    /** Asks something with one answer: `done(answer)`; `answer.error` if it failed. Returns its number. */
    function ask(request, done) {
        const id = root.nextId++;
        if (done) root.waiting[id] = done;
        root.send(Object.assign({ id: id }, request));
        return id;
    }

    /** Starts a task. `after(result)` is called when it ends, however it ends. */
    function start(kind, request, window, after) {
        const id = root.nextId++;
        const job = Object.assign({ kind: kind }, request);
        root.jobs = [...root.jobs, {
            id: id, kind: kind, count: request.uris?.length ?? 1, to: request.toName ?? "", window: window, after: after ?? null,
            since: Date.now(), paused: false, progress: null
        }];
        root.send(Object.assign(job, { do: "job", job: id }));
        return id;
    }

    function updateJob(id, change) {
        root.jobs = root.jobs.map(j => j.id === id ? Object.assign({}, j, change) : j);
    }

    function pause(id, on) {
        root.send({ do: "pause", job: id, on: on });
        root.updateJob(id, { paused: on });
    }

    function cancel(id) {
        root.send({ do: "cancel", job: id });
        root.asking = root.asking.filter(q => q.job !== id);
        root.updateJob(id, { stopping: true });
    }

    /** The window closes and its tasks go on alone, except those that wait for an answer. */
    function orphan(window) {
        for (const j of root.jobs.filter(j => j.window === window)) {
            root.updateJob(j.id, { window: null, after: null });
            if (root.asking.some(q => q.job === j.id)) root.stopAlone(j.id);
        }
    }

    function stopAlone(id) {
        root.updateJob(id, { asked: true });
        root.cancel(id);
    }

    function tellAlone(job, e) {
        const text = e.state === "failed" ? e.error : job.asked ? Translation.tr("It stopped because it had something to ask") : e.state === "ok" ? Translation.tr("The work has finished") : "";
        if (text) Quickshell.execDetached(["notify-send", "-a", Translation.tr("Files"), "-i", "liminal-archivos", "--", Translation.tr("Files"), text.charAt(0).toUpperCase() + text.slice(1)]);
    }

    function answer(question, choice, all) {
        root.asking = root.asking.filter(q => q.job !== question.job || q.q !== question.q);
        root.send({ do: "answer", job: question.job, q: question.q, choice: choice, all: all });
    }

    function set(key, value) {
        if (root.settings[key] === value) return;
        root.settings = Object.assign({}, root.settings, { [key]: value });
        saveTimer.restart();
    }

    Timer {
        id: saveTimer
        interval: 400
        onTriggered: root.ask({ do: "prefs", prefs: root.settings })
    }

    function setFavorites(uris) {
        root.set("favorites", uris);
        root.ask({ do: "places", uris: uris }, r => root.favorites = r.places ?? []);
    }

    function addFavorites(uris) {
        const now = root.settings.favorites;
        root.setFavorites([...now, ...uris.filter(u => !now.includes(u))]);
    }

    function copy(uris, cut) {
        root.cut = Ids.texts(cut ? uris : []);
        root.ask({ do: "copy", uris: uris, cut: cut }, () => root.filesCopied());
    }

    function typeName(mime) {
        return root.typeNames[mime] ?? mime;
    }

    // What is far

    readonly property var farPlaces: [...servers.filter(s => s.uri), ...phones.filter(p => p.uri).map(p => Object.assign({ phone: true }, p))]

    /** Servers and phones: what reads from there may never answer. */
    function isFar(uri) {
        return /^file:\/\/\/run\/user\/\d+\/gvfs\//.test(uri);
    }

    /** The server or phone where that address is, if it is connected. */
    function farPlace(uri) {
        if (!root.isFar(uri)) return null;
        return root.farPlaces.find(p => uri === p.uri || uri.startsWith(p.uri + "/")) ?? null;
    }

    function farIcon(place) {
        return place.phone ? "smartphone" : place.kind === "sftp" ? "dns" : "folder_shared";
    }

    property var lastPlaces: ({}) // Where each one was, to come back to it

    function setNet(net) {
        for (const p of [...net.servers ?? [], ...net.phones ?? []]) if (p.uri) root.lastPlaces[p.id] = p.uri;
        root.servers = net.servers ?? [];
        root.phones = net.phones ?? [];
    }

    /** Looks for servers in the network, unless it has just been done. */
    function discover(now) {
        if (root.looking || !root.ready || !now && Date.now() - root.lookedAt < 60000) return;
        root.looking = true;
        root.ask({ do: "discover" }, r => {
            root.looking = false;
            root.lookedAt = Date.now();
            root.found = r.found ?? [];
        });
    }

    /** Connects with what is known. `done(answer)`, like that of `ask`. */
    function connectTo(id, request, done) {
        if (root.connecting.includes(id)) return;
        root.connecting = [...root.connecting, id];
        root.ask(request, r => {
            root.connecting = root.connecting.filter(i => i !== id);
            done(r);
        });
    }

    // Texts

    function count(n) {
        return n === 1 ? Translation.tr("1 item") : Translation.tr("%1 items").arg(n.toLocaleString(Qt.locale(), "f", 0));
    }

    function size(bytes) {
        return StringUtils.size(bytes);
    }

    function date(seconds, long) {
        const d = new Date(seconds * 1000);
        const time = d.toLocaleTimeString(Translation.locale, "HH:mm");
        if (long) return `${d.toLocaleDateString(Translation.locale, "d MMM yyyy")}, ${time}`;
        const start = new Date();
        start.setHours(0, 0, 0, 0);
        const days = (start - d) / 86400000;
        if (days <= 0 && days > -1) return Translation.tr("Today, %1").arg(time);
        if (days > 0 && days <= 1) return Translation.tr("Yesterday, %1").arg(time);
        return d.toLocaleDateString(Translation.locale, d.getFullYear() === start.getFullYear() ? "d MMM" : "d MMM yyyy") + (d.getFullYear() === start.getFullYear() ? `, ${time}` : "");
    }

    function duration(seconds) {
        const s = Math.round(seconds), two = n => String(n).padStart(2, "0");
        const h = Math.floor(s / 3600), m = Math.floor(s / 60) % 60;
        return h > 0 ? `${h}:${two(m)}:${two(s % 60)}` : `${m}:${two(s % 60)}`;
    }

    function timeLeft(seconds) {
        if (seconds < 60) return Translation.tr("%1 s left").arg(Math.max(1, Math.round(seconds)));
        if (seconds < 3600) return Translation.tr("%1 min left").arg(Math.round(seconds / 60));
        return Translation.tr("%1 h left").arg((seconds / 3600).toLocaleString(Qt.locale(), "f", 1));
    }

    function handle(e) {
        switch (e.ev) {
        case "reply": {
            const done = root.waiting[e.id];
            delete root.waiting[e.id];
            if (done) done(e);
            break;
        }
        case "look":
            root.looked(e.u, e);
            break;
        case "types":
            root.typeNames = Object.assign({}, root.typeNames, e.types);
            break;
        case "progress": {
            const job = root.jobs.find(j => j.id === e.job);
            if (job) root.updateJob(e.job, { progress: e });
            break;
        }
        case "ask":
            if (root.jobs.some(j => j.id === e.job && j.window)) root.asking = [...root.asking, e];
            else root.stopAlone(e.job);
            break;
        case "done": {
            const job = root.jobs.find(j => j.id === e.job);
            root.undoKind = e.undo ?? "";
            root.redoKind = e.redo ?? "";
            root.trashFull = e.trash ?? root.trashFull;
            root.asking = root.asking.filter(q => q.job !== e.job);
            root.finished(Object.assign(e, { task: job }));
            job?.after?.(e);
            if (job && !job.window) root.tellAlone(job, e);
            root.jobs = root.jobs.filter(j => j.id !== e.job);
            break;
        }
        case "measured":
            root.measured(e);
            break;
        case "drives":
            root.drives = e.drives;
            break;
        case "net":
            root.setNet(e.net);
            break;
        case "lost": // The tabs find out by «net» and by their own errors
            break;
        default:
            root.tabs[e.view]?.handle(e);
        }
    }

    Process {
        id: engine
        command: ["liminal", "files", "serve"]
        running: true
        stdinEnabled: true
        stdout: SplitParser {
            onRead: line => root.handle(JSON.parse(line))
        }
        stderr: SplitParser {
            onRead: line => console.warn(line)
        }
        onStarted: root.ask({ do: "hello" }, r => {
            root.home = r.home;
            root.userDirs = r.dirs;
            root.formats = r.formats;
            root.trashFull = r.trash;
            if (r.drives) root.drives = r.drives;
            if (r.net) root.setNet(r.net);
            root.settings = Object.assign({}, root.defaultPrefs, r.prefs ?? {});
            root.setFavorites(root.settings.favorites);
            root.ready = true;
            root.discover(false);
        })
        onExited: code => {
            // Without the engine nothing works: better to start again than to seem frozen.
            console.error(`[Archivos] The engine stopped (${code})`);
            root.jobs = [];
            root.asking = [];
            root.connecting = [];
            root.looking = false;
            restartTimer.start();
        }
    }

    Timer {
        id: restartTimer
        interval: 500
        onTriggered: {
            engine.running = true;
            for (const id in root.tabs) root.tabs[id].reload();
        }
    }
}
