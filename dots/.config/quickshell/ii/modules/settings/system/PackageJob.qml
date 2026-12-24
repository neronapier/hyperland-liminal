import QtQuick
import Quickshell.Io
import qs.modules.common.functions
import qs.services

/** Installs or removes packages for a page, as the window of Programs does. What it says is shown by `PackageProgress`. */
Process {
    id: root

    property var packages: []
    property bool removing: false
    property string stage
    property real percent: 0
    property real got: 0
    property real total: 0
    property bool cancellable: false
    property string code
    /** Why it could not be done; empty if nothing has failed. */
    property string failure
    /** The system is older than what the servers have: it can only be installed by updating everything. */
    readonly property bool stale: root.code === "stale"
    readonly property bool busy: root.running

    signal done()

    function install(packages: var, update: bool) {
        root.start(packages, false, ["liminal", "apps", "install", ...(update ? ["--update"] : []), "--", ...packages]);
    }
    function remove(packages: var) {
        root.start(packages, true, ["liminal", "apps", "remove", "--", ...packages]);
    }
    function start(packages: var, removing: bool, order: var) {
        if (root.running || packages.length === 0) return;
        root.packages = packages;
        root.removing = removing;
        root.stage = "permission";
        root.percent = root.got = root.total = 0;
        root.cancellable = false;
        root.clear();
        root.exec(order);
    }
    function cancel() {
        root.cancellable = false;
        cancelling.running = true;
    }
    function clear() {
        root.code = root.failure = "";
    }

    function explain(code: string, text: string): string {
        const known = {
            running: Translation.tr("There is another operation in progress. Try again when it ends."),
            denied: Translation.tr("Permission could not be asked for."),
            dismissed: Translation.tr("Nothing has been changed: permission is needed"),
            network: Translation.tr("The connection was lost or the servers do not answer. Nothing has changed; what was already downloaded is kept."),
            stale: Translation.tr("To install it, the system has to be updated at the same time."),
            vital: Translation.tr("The system needs it."),
            elsewhere: Translation.tr("Restart first: an earlier copy of the system is in use."),
            copy: Translation.tr("The copy to go back could not be made, so nothing has changed."),
            interrupted: Translation.tr("It was cut halfway. Open Programs to finish it."),
            boot: Translation.tr("The new kernel cannot start. Go back to the earlier copy before turning the computer off."),
            unsigned: Translation.tr("It has been installed, but part of the startup is not signed. Before restarting, go to Settings › Firmware › Secure Boot and press “Sign again”.")
        };
        const numbers = text.match(/\d+/g) ?? [];
        if (code === "space" && numbers.length === 2)
            return Translation.tr("There is not enough space: %1 are needed and %2 are free.").arg(StringUtils.size(Number(numbers[0]))).arg(StringUtils.size(Number(numbers[1])));
        if (code === "boot-space") return Translation.tr("There is no space left in the boot partition. Nothing has been changed.");
        return known[code] ?? (text.split("\n")[0] || Translation.tr("Something went wrong"));
    }

    stdout: SplitParser {
        onRead: line => {
            let e;
            try {
                e = JSON.parse(line);
            } catch (error) {
                return;
            }
            if (e.stage) {
                root.stage = e.stage;
                root.cancellable = e.cancellable ?? false;
            }
            if (e.percent !== undefined) root.percent = e.percent;
            if (e.total !== undefined) {
                root.got = e.done ?? 0;
                root.total = e.total;
            }
            // There is nobody here to answer: what pacman would do by itself.
            if (e.question) answering.exec(["liminal", "apps", "answer", String(e.question.id), String(e.question.default)]);
            if (e.error !== undefined && e.code !== "cancelled") {
                root.code = e.code;
                root.failure = root.explain(e.code, e.error);
            } else if (e.error !== undefined) {
                root.code = "cancelled";
            }
        }
    }
    onExited: code => {
        root.stage = "";
        if (code === 0) root.done();
        else if (root.code.length === 0) {
            root.code = "other";
            root.failure = Translation.tr("Something went wrong");
        }
    }

    readonly property Process answering: Process { id: answering }
    readonly property Process cancelling: Process {
        id: cancelling
        command: ["liminal", "apps", "cancel"]
    }
}
