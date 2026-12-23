import QtQuick
import qs.modules.settings.system
import qs.services

/** Confirms going back to a copy, or deleting it. */
SettingDialog {
    id: root
    property var copy: null
    property bool forget: false
    readonly property bool inUse: root.copy !== null && Programs.status?.running === root.copy.id

    function ask(copy: var, forget: bool) {
        root.copy = copy;
        root.forget = forget;
        root.open();
    }

    danger: root.forget
    title: root.forget ? Translation.tr("Delete this copy?") : root.inUse ? Translation.tr("Stay with this copy?") : Translation.tr("Go back to this copy?")
    description: root.copy === null ? "" : (root.forget ? Translation.tr("It will no longer be possible to go back to how the system was on %1.")
        : Programs.status?.pending ? Translation.tr("The system will be as it was on %1, before the change that was cut. Your personal files are not touched. It takes effect when you restart.")
        : Translation.tr("The programs and the settings of the system will be as they were on %1. Your personal files are not touched, and what there is now is kept as another copy. It takes effect when you restart."))
        .replace("%1", Programs.date(root.copy.time))
    acceptText: root.forget ? Translation.tr("Delete") : root.inUse ? Translation.tr("Stay") : Translation.tr("Go back")
    onAccepted: {
        root.close();
        if (root.forget) Programs.forget(root.copy.id);
        else Programs.restore(root.copy.id);
    }
}
