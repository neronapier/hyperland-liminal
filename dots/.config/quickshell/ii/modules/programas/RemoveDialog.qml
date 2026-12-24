import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** What goes away with a program. */
SettingDialog {
    id: root
    property var program: null
    readonly property var plan: command.result
    readonly property bool ready: !command.busy && root.plan !== null
    readonly property var needed: root.ready ? Object.values(root.plan.required ?? []) : []
    readonly property var others: root.ready ? (root.plan.removed ?? []).filter(p => p !== root.program?.package) : []
    readonly property bool possible: root.ready && !root.plan.error && !root.plan.vital

    function ask(program: var) {
        root.program = program;
        command.result = null;
        command.ask(["liminal", "apps", "plan", ...Programs.from(program), "remove", program.package]);
        root.open();
    }

    danger: true
    title: (root.ready && !root.possible ? Translation.tr("%1 cannot be removed") : Translation.tr("Remove %1?")).replace("%1", root.program?.name ?? "")
    description: {
        if (!root.ready) return "";
        if (root.needed.length > 0) return Translation.tr("It is needed by %1. Remove that first.").replace("%1", root.needed.map(p => Programs.nameOf(p)).join(", "));
        if (root.plan.vital) return Translation.tr("The system needs %1, which would go away with it.").replace("%1", root.plan.vital);
        if (root.plan.error) return root.plan.error;
        return Translation.tr("%1 will be freed. Your documents and its settings in your personal folder stay.").replace("%1", Programs.size(root.plan.size));
    }
    showAccept: !root.ready || root.possible
    acceptEnabled: root.possible
    acceptText: Translation.tr("Remove")
    cancelText: root.ready && !root.possible ? Translation.tr("Close") : Translation.tr("Cancel")
    error: command.error
    onAccepted: {
        root.close();
        Programs.remove(root.program);
    }

    property SystemCommand command: SystemCommand {}

    StyledText {
        visible: root.possible && root.others.length > 0
        Layout.fillWidth: true
        text: Translation.tr("What only it used also goes away: %1").replace("%1", root.others.slice(0, 12).join(", ") + (root.others.length > 12 ? "…" : ""))
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
        font.pixelSize: Appearance.font.pixelSize.smallie
        color: Appearance.colors.colOnSurfaceVariant
    }
}
