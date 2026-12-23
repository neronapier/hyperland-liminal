import QtQuick
import qs.services

/** Changes the password that the disk asks for at startup. */
SettingDialog {
    id: root
    property var explain
    signal changed(int others)

    title: Translation.tr("Change the disk password")
    description: Translation.tr("It is not the one of your user. The recovery key stays the same.")
    acceptText: Translation.tr("Change")
    busy: change.busy
    acceptEnabled: current.text.length > 0 && next.text.length >= 8 && repeat.text === next.text

    onAboutToShow: {
        root.error = "";
        current.focusInput();
    }
    onClosed: current.text = next.text = repeat.text = ""
    onAccepted: {
        root.error = "";
        change.ask(["liminal", "system", "encryption", "password"], JSON.stringify({ current: current.text, new: next.text }));
    }

    SystemCommand {
        id: change
        onDone: result => {
            root.close();
            root.changed(result?.others ?? 0);
        }
        onFailed: error => {
            root.error = root.explain(error);
            current.focusInput();
        }
    }

    SettingField {
        id: current
        secret: true
        enabled: !root.busy
        label: Translation.tr("Current password or recovery key")
        onAccepted: next.focusInput()
    }
    SettingField {
        id: next
        secret: true
        enabled: !root.busy
        label: Translation.tr("New password")
        problem: text.length > 0 && text.length < 8 ? Translation.tr("At least 8 characters") : ""
        onAccepted: repeat.focusInput()
    }
    SettingField {
        id: repeat
        secret: true
        enabled: !root.busy
        label: Translation.tr("Repeat the password")
        problem: text.length > 0 && text !== next.text ? Translation.tr("They are not the same") : ""
        onAccepted: root.submit()
    }
}
