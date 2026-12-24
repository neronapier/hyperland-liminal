import QtQuick
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** Only appears when installing also means updating the whole system. */
SettingDialog {
    id: root
    property var packages: []
    property var plan: null
    property bool agreed: false
    signal declined()
    onClosed: if (!root.agreed) root.declined()

    /** Installs straight away, unless there is something to say first. */
    function ask(program: var) {
        const packages = [program.package];
        // Flathub does not touch the system
        if (program.repo === "flathub") {
            Programs.installFlathub(program.package);
            return;
        }
        root.packages = packages;
        root.plan = null;
        root.agreed = false;
        command.ask(["liminal", "apps", "plan", "install", ...packages], undefined, plan => {
            root.plan = plan;
            if (plan.update && plan.updated > 0) root.open();
            else Programs.install(packages, plan.update);
        });
    }

    title: Translation.tr("The system has to be updated too")
    description: Translation.tr("%1 needs newer versions of parts of the system. Mixing old and new ones breaks things, so everything is updated at once.").replace("%1", Programs.titleOf(root.packages))
    acceptText: Translation.tr("Update and install")
    onAccepted: {
        root.agreed = true;
        root.close();
        Programs.install(root.packages, true);
    }

    property SystemCommand command: SystemCommand {
        // The operation itself will say what is wrong
        onFailed: Programs.install(root.packages, false)
    }

    StyledText {
        width: parent?.width ?? 0
        text: root.plan === null ? "" : `${Programs.count(root.plan.updated, Translation.tr("1 update"), Translation.tr("%1 updates"))} · ${Translation.tr("%1 to download").replace("%1", Programs.size(root.plan.download))}`
        font.weight: Font.Medium
        color: Appearance.colors.colOnSurface
    }
}
