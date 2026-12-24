import QtQuick
import Quickshell.Io
import qs.services

/** A question to `liminal-setup`, answered in JSON. Of those that come while one is running, only the last one is asked. */
Process {
    id: call
    property string input: ""
    property bool answered: true
    property var next: null // Only the last request counts
    signal done(var result)

    function ask(args, input) {
        if (call.running || !call.answered) {
            call.next = [args, input];
            return;
        }
        call.command = ["sudo", "-n", "liminal-setup", ...args];
        call.input = input;
        call.answered = false;
        call.stdinEnabled = input !== "";
        call.running = true;
    }
    function finish(text) {
        if (call.answered)
            return;
        call.answered = true;
        if (call.next) {
            const [args, input] = call.next;
            call.next = null;
            call.ask(args, input);
            return;
        }
        let result;
        try {
            result = JSON.parse(text);
        } catch (e) {
            result = { error: Translation.tr("The installer engine did not answer. Try again, or restart from the USB drive.") };
        }
        call.done(result);
    }
    onStarted: {
        if (!call.stdinEnabled)
            return;
        call.write(call.input);
        call.input = "";
        call.stdinEnabled = false; // Closes it, so that the engine stops reading
    }
    onRunningChanged: if (!call.running) // It may not even have started
        Qt.callLater(() => { if (!call.running) call.finish(call.stdout.text); })
    stdout: StdioCollector {}
}
