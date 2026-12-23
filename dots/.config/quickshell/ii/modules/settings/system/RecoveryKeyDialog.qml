import QtQuick
import QtQuick.Layouts
import Quickshell.Io
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/**
 * Creates another recovery key. The previous one goes on being valid until the person says that the new one has been kept; closing
 * this before that leaves everything as it was.
 */
SettingDialog {
    id: root
    property var explain
    property bool replaces: false
    property string key
    property bool finishing: false
    readonly property bool shown: root.key.length > 0
    signal created()

    dialogWidth: root.shown ? 640 : 440
    title: root.shown ? Translation.tr("Keep the recovery key of the disk") : root.replaces ? Translation.tr("Create another recovery key") : Translation.tr("Create a recovery key")
    description: root.shown ? (root.replaces ? Translation.tr("It will not be shown again. When you finish, the previous one stops working.") : Translation.tr("It will not be shown again. It opens the disk if you forget the password."))
        : root.replaces ? Translation.tr("The previous one will no longer open the disk. The password stays the same.") : Translation.tr("A long key that opens the disk if you forget the password")
    acceptText: root.shown ? Translation.tr("Finish") : Translation.tr("Create")
    acceptEnabled: root.shown ? kept.checked : current.text.length > 0
    busy: talk.running && (!root.shown || root.finishing)

    function clear() {
        root.key = "";
        root.finishing = false;
        current.text = "";
        kept.checked = false;
    }
    onAboutToShow: {
        root.error = "";
        root.clear();
        current.focusInput();
    }
    onClosed: {
        // It understands the end of the input as «no».
        if (talk.running) talk.stdinEnabled = false;
        root.clear();
    }
    onAccepted: {
        root.error = "";
        if (root.shown) {
            root.finishing = true;
            talk.write("keep\n");
            return;
        }
        talk.done = false;
        talk.stdinEnabled = true;
        talk.running = true;
    }

    Process {
        id: talk
        property bool done: false
        command: ["liminal", "system", "encryption", "recovery"]
        onStarted: {
            talk.write(JSON.stringify({ current: current.text }) + "\n");
            current.text = "";
        }
        stdout: SplitParser {
            onRead: line => {
                let said;
                try {
                    said = JSON.parse(line);
                } catch (e) {
                    return;
                }
                if (said.key && root.opened) root.key = said.key;
                if (said.done) talk.done = true;
            }
        }
        stderr: StdioCollector { id: problem }
        onExited: {
            if (talk.done) {
                root.close();
                root.created();
                return;
            }
            if (!root.opened) return;
            const text = problem.text.trim().split("\n").pop().replace(/^liminal(-admin)?: /, "");
            root.error = text.length > 0 ? root.explain(text) : Translation.tr("Something went wrong");
            root.clear();
            current.focusInput();
        }
    }

    SettingField {
        id: current
        visible: !root.shown
        enabled: !root.busy
        secret: true
        label: root.replaces ? Translation.tr("Password of the disk or current recovery key") : Translation.tr("Disk password")
        onAccepted: root.submit()
    }
    RecoveryKey {
        visible: root.shown
        Layout.fillWidth: true
        key: root.key
        computer: host.text().trim()
    }
    RowLayout {
        visible: root.shown
        Layout.fillWidth: true
        spacing: 12
        StyledText {
            Layout.fillWidth: true
            text: Translation.tr("I have written it down or saved it")
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurface
        }
        StyledSwitch {
            id: kept
            activeFocusOnTab: true
            Accessible.name: Translation.tr("I have written it down or saved it")
            FocusRing { radius: height / 2 }
        }
    }
    FileView {
        id: host
        path: "/etc/hostname"
        blockLoading: true
        printErrors: false
    }
}
