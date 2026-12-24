pragma Singleton
pragma ComponentBehavior: Bound
import QtQuick
import Quickshell
import Quickshell.Io
import qs.modules.common.functions
import qs.services
import qs.modules.settings.system

/**
 * What the window knows about programs, and the operation in progress. Everything is done by `liminal apps`.
 */
Singleton {
    id: root

    readonly property var explore: exploreCommand.result
    readonly property var updates: updatesCommand.result
    readonly property var status: statusCommand.result
    readonly property bool checking: updatesCommand.busy
    readonly property string exploreError: exploreCommand.error
    readonly property string updatesError: updatesCommand.error
    readonly property int updateCount: root.updates?.count ?? 0

    /** { kind, title, packages, stage, percent, done, total, item, n, of, hook, who, cancellable }, or null. */
    property var job: null
    property var question: null
    /** How the last one ended: { ok, kind, title, packages, code, error, copy, reboot, pacnew, hooks }. */
    property var outcome: null
    /** The password is being asked. */
    readonly property bool asking: work.running && root.job?.stage === "permission"
    readonly property bool busy: root.job !== null

    /** Names that people know, by package. */
    property var names: ({})

    /** Something was installed, removed or updated. */
    signal changed()

    readonly property var categories: ({
        internet: { icon: "language", name: Translation.tr("Internet") },
        office: { icon: "description", name: Translation.tr("Office") },
        graphics: { icon: "brush", name: Translation.tr("Graphics and photos") },
        media: { icon: "play_circle", name: Translation.tr("Music and video") },
        games: { icon: "stadia_controller", name: Translation.tr("Games") },
        education: { icon: "school", name: Translation.tr("Education and science") },
        develop: { icon: "code", name: Translation.tr("Development") },
        tools: { icon: "handyman", name: Translation.tr("Utilities") },
        system: { icon: "settings_suggest", name: Translation.tr("System tools") }
    })

    function size(bytes: real): string {
        return StringUtils.size(Math.abs(bytes));
    }

    function count(n: int, one: string, many: string): string {
        return (n === 1 ? one : many).replace("%1", n.toLocaleString(Qt.locale(), "f", 0));
    }

    function date(seconds: real): string {
        const d = new Date(seconds * 1000);
        const time = DateTime.clockText(`${d.getHours()}:${d.getMinutes()}`);
        const days = Math.round((new Date().setHours(0, 0, 0, 0) - new Date(d).setHours(0, 0, 0, 0)) / 86400000);
        const day = days === 0 ? Translation.tr("Today") : days === 1 ? Translation.tr("Yesterday")
            : Translation.locale.toString(d, Translation.tr("MMMM d"));
        return `${day}, ${time}`;
    }

    /** The option that says where a program is from. */
    function from(program: var): var {
        return program?.repo === "flathub" ? ["--flathub"] : [];
    }

    function learn(items: var) {
        const names = root.names;
        for (const i of items ?? []) names[i.package] = i.name;
        root.names = names;
    }
    function nameOf(item: string): string {
        return root.names[item] ?? item;
    }

    /** The title of an operation: the name of the program, or how many there are. */
    function titleOf(packages: var): string {
        // The texts in the language of the user come in another package, which is not another program.
        packages = packages.filter(p => !packages.some(other => p !== other && p.startsWith(other + "-")));
        return packages.length === 1 ? root.nameOf(packages[0]) : root.count(packages.length, Translation.tr("1 program"), Translation.tr("%1 programs"));
    }

    function refresh(online: bool) {
        updatesCommand.ask(["liminal", "apps", "updates", ...(online ? [] : ["--cached"])]);
        exploreCommand.ask(["liminal", "apps", "explore"]);
        statusCommand.ask(["liminal", "apps", "status"]);
    }

    function install(packages: var, update: bool) {
        root.start("install", packages, ["liminal", "apps", "install", ...(update ? ["--update"] : []), ...packages]);
    }
    function installFlathub(id: string) {
        root.start("install", [id], ["liminal", "apps", "install", "--flathub", id]);
    }
    function remove(program: var) {
        root.start("remove", [program.package], ["liminal", "apps", "remove", ...root.from(program), program.package]);
    }
    function update() {
        root.start("update", [], ["liminal", "apps", "update"]);
    }
    function repair() {
        root.start("repair", [], ["liminal", "apps", "repair"]);
    }
    function restore(copy: string) {
        root.start("restore", [copy], ["liminal", "apps", "restore", copy]);
    }
    function forget(copy: string) {
        root.start("forget", [copy], ["liminal", "apps", "forget", copy]);
    }
    function cancel() {
        Quickshell.execDetached(["liminal", "apps", "cancel"]);
        root.job = Object.assign({}, root.job, { cancellable: false, cancelling: true });
    }
    function answer(option: int) {
        const id = root.question.id;
        root.question = null;
        Quickshell.execDetached(["liminal", "apps", "answer", String(id), String(option)]);
    }

    function start(kind: string, packages: var, args: var) {
        if (root.busy) return;
        root.outcome = null;
        root.job = { kind: kind, packages: packages, stage: "permission", percent: 0, cancellable: false };
        work.exec(args);
    }
    /** One that was already going on when the window opened. */
    function follow() {
        if (root.busy) return;
        root.job = { kind: "", packages: [], stage: "resolve", percent: 0, cancellable: false };
        work.exec(["liminal", "apps", "watch"]);
    }

    function read(line: string) {
        let v;
        try {
            v = JSON.parse(line);
        } catch (e) {
            return;
        }
        const job = root.job ?? {};
        if (v.job) {
            root.job = Object.assign({}, job, { kind: v.job, packages: v.packages, stage: "resolve", percent: 0, flathub: v.flathub ?? false });
        } else if (v.names) {
            root.names = Object.assign({}, root.names, v.names);
        } else if (v.stage) {
            root.job = Object.assign({}, job, { stage: v.stage, who: v.who ?? "", cancellable: v.cancellable && !job.cancelling, item: "", hook: "" });
        } else if (v.percent !== undefined) {
            root.job = Object.assign({}, job, { percent: Math.max(v.percent, job.percent ?? 0), done: v.done ?? 0, total: v.total ?? 0,
                item: v.package ?? "", hook: v.hook ?? "", n: v.n ?? 0, of: v.of ?? 0 });
        } else if (v.plan) {
            root.job = Object.assign({}, job, { plan: v.plan });
        } else if (v.question) {
            root.question = v.question;
        } else if (v.answered) {
            root.question = null;
        } else if (v.done || v.error !== undefined) {
            root.question = null;
            root.outcome = Object.assign({ kind: job.kind, packages: job.packages, ofFlathub: (job.flathub ?? false) && !v.system, ok: v.done === true, code: "", copy: "", reboot: [], pacnew: [] }, v);
        }
    }

    Process {
        id: work
        stdout: SplitParser { onRead: line => root.read(line) }
        onExited: code => {
            const job = root.job;
            root.question = null;
            // `watch` with nothing to follow says nothing
            if (!root.outcome && code !== 0)
                root.outcome = { kind: job.kind, packages: job.packages, ok: false, code: "other", error: "", copy: "", reboot: [], pacnew: [] };
            // Closing the password is a decision, not a failure to tell about.
            if (root.outcome?.code === "dismissed" || root.outcome?.code === "cancelled") root.outcome = null;
            root.job = null;
            root.refresh(false);
            root.changed();
        }
    }

    SystemCommand {
        id: exploreCommand
        onDone: v => root.learn(v?.featured)
    }
    SystemCommand {
        id: updatesCommand
        onDone: v => root.learn(v?.items)
    }
    SystemCommand {
        id: statusCommand
        onDone: v => {
            if (v?.busy && v.mine) root.follow();
        }
    }
    // The list of copies is written a little after the operation ends
    FileView {
        path: "/run/liminal/apps/copies.json"
        watchChanges: true
        printErrors: false
        onFileChanged: {
            this.reload();
            statusCommand.ask(["liminal", "apps", "status"]);
        }
    }
}
