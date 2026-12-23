pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** What pacman cannot decide by itself. Closing it chooses the cautious answer. */
SettingDialog {
    id: root
    readonly property var question: Programs.question
    readonly property string kind: root.question?.kind ?? ""
    property int choice: 0
    property bool answered: false

    onQuestionChanged: {
        if (root.question) {
            root.answered = false;
            root.choice = root.question.default ?? 0;
            root.open();
        } else {
            root.answered = true;
            root.close();
        }
    }
    onClosed: if (!root.answered && root.question) Programs.answer(root.question.default ?? 1)

    title: ({
        conflict: Translation.tr("Replace %1 with %2?").replace("%1", Programs.nameOf(root.question?.old ?? "")).replace("%2", Programs.nameOf(root.question?.new ?? "")),
        provider: Translation.tr("Which one do you prefer?"),
        key: Translation.tr("Trust a new signature?")
    })[root.kind] ?? ""
    description: ({
        conflict: Translation.tr("They cannot be installed at the same time. If you do not replace it, nothing changes."),
        provider: Translation.tr("Several packages can do what is needed (%1). If you are not sure, leave the first one.").replace("%1", root.question?.of ?? ""),
        key: Translation.tr("A package is signed with a key that this computer does not know yet: %1. Accept only if you know whose it is.").replace("%1", root.question?.key ?? "")
    })[root.kind] ?? ""
    acceptText: ({ conflict: Translation.tr("Replace"), provider: Translation.tr("Continue"), key: Translation.tr("Trust") })[root.kind] ?? ""
    cancelText: root.kind === "provider" ? Translation.tr("Cancel") : Translation.tr("Do not")
    showCancel: root.kind !== "provider"
    danger: root.kind === "key"
    onAccepted: {
        root.answered = true;
        Programs.answer(root.kind === "provider" ? root.choice : 0);
        root.close();
    }

    Repeater {
        model: root.kind === "provider" ? root.question.options : []
        SettingRadio {
            required property string modelData
            required property int index
            title: modelData
            active: root.choice === index
            onChosen: root.choice = index
        }
    }
}
