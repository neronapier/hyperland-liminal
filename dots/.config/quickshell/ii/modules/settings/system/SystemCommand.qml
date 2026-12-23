import QtQuick
import Quickshell.Io
import qs.services

/**
 * Asks something of `liminal system …`. Calls made while another is running wait for their turn.
 */
Process {
    id: root

    property var result: null
    property string error: ""
    /** The last failure was only that permission was not given. */
    property bool denied: false
    property bool loaded: false
    readonly property bool busy: running || queue.length > 0
    property var queue: []
    property var current: null

    signal done(var result)
    signal failed(string error)

    // Secrets go in `input`: arguments can be seen by any program.
    function ask(args: var, input: var, then: var) {
        root.queue = [...root.queue, { args: args, input: input, then: then }];
        root.next();
    }

    function next() {
        if (root.running || root.current || root.queue.length === 0) return;
        root.current = root.queue[0];
        root.queue = root.queue.slice(1);
        root.stdinEnabled = true;
        root.exec(root.current.args);
    }

    onStarted: {
        // Always closed, or whoever reads it would wait forever.
        root.write(root.current?.input ?? "");
        root.stdinEnabled = false;
    }

    stdout: StdioCollector { id: out }
    stderr: StdioCollector { id: err }

    onExited: code => {
        const call = root.current;
        root.current = null;
        if (code === 0) {
            const text = out.text.trim();
            let value = null;
            try {
                value = text.length > 0 ? JSON.parse(text) : null;
            } catch (e) {
                value = text;
            }
            root.error = "";
            root.result = value;
            root.loaded = true;
            root.done(value);
            if (call?.then) call.then(value);
        } else {
            root.denied = code === 126;
            const text = err.text.trim().split("\n").pop().replace(/^liminal: /, "");
            root.error = text.length > 0 ? text.charAt(0).toUpperCase() + text.slice(1) : Translation.tr("Something went wrong");
            root.failed(root.error);
        }
        root.next();
    }
}
