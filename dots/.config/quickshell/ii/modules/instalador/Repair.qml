pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import qs.services

/** What «Repair a system» knows. Everything is decided by `liminal-setup repair`; what it does is followed in `Setup`. */
Singleton {
    id: root

    property var systems: []
    property bool finding: false
    property string findError: ""

    // ---- The one that was chosen
    property string device: ""
    readonly property var system: root.systems.find(s => s.root === root.device) ?? null
    property string password: ""
    property bool looking: false
    property string lookError: ""
    /** What `look` says: what is wrong with it, what will be done and its copies. */
    property var report: null
    /** The copy to go back to; empty to keep the system as it is. */
    property string copy: ""
    signal looked

    readonly property var faults: (root.report?.problems ?? []).filter(p => p.level === "fault")
    readonly property var dangers: (root.report?.problems ?? []).filter(p => p.level === "danger")
    readonly property bool ready: root.system !== null && !root.system.busy && !root.system.broken && !root.system.unfinished && (!root.system.locked || root.password !== "")

    function find() {
        root.finding = true;
        root.findError = "";
        findCall.ask(["repair", "find", Translation.languageCode], "");
    }
    function choose(device) {
        if (device === root.device)
            return;
        root.device = device;
        root.password = "";
        root.lookError = "";
        root.report = null;
        root.copy = "";
    }
    function request() {
        return { lang: Translation.languageCode, root: root.system.root, id: root.system.id, password: root.system.locked ? root.password : "", copy: root.copy };
    }
    function look() {
        if (!root.ready || root.looking)
            return;
        root.looking = true;
        root.lookError = "";
        root.copy = "";
        lookCall.ask(["repair", "look"], JSON.stringify(root.request()));
    }
    function start() {
        Setup.start(["repair", "run"], root.request());
    }
    /** Nothing of it is needed any more, and the password less than anything. */
    function forget() {
        root.choose("");
        root.password = "";
    }

    EngineCall {
        id: findCall
        onDone: result => {
            root.finding = false;
            root.findError = Setup.sentence(result.error ?? "");
            root.systems = result.systems ?? [];
            if (!root.system) {
                const usable = root.systems.filter(s => !s.busy && !s.broken && !s.unfinished);
                root.choose(usable.length === 1 ? usable[0].root : "");
            }
        }
    }
    EngineCall {
        id: lookCall
        onDone: result => {
            root.looking = false;
            root.lookError = Setup.sentence(result.error ?? "");
            root.report = result.error ? null : result;
            if (result.error)
                return;
            // A file that is missing can be brought back; an update that was cut is safer from before it.
            root.copy = result.problems.some(p => p.key === "cut") ? result.suggested : "";
            root.looked();
        }
    }

    function date(seconds) {
        return new Date(seconds * 1000).toLocaleString(Setup.numbers, "d MMM yyyy");
    }
    function copyName(copy) {
        const day = new Date(copy.time * 1000).toLocaleString(Setup.numbers, "d MMM yyyy, HH:mm");
        const what = ({
            update: Translation.tr("Before updating the system"),
            install: Translation.tr("Before installing %1").arg(copy.packages[0] ?? ""),
            remove: Translation.tr("Before removing %1").arg(copy.packages[0] ?? ""),
            repair: Translation.tr("Before repairing"),
            restore: Translation.tr("What there was before going back")
        })[copy.reason] ?? "";
        return what ? `${day} · ${what}` : day;
    }
}
