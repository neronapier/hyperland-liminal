pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * What a task needs to know to go on.
 */
FilesDialog {
    id: root
    required property var question
    readonly property bool exists: question.what === "exists"
    property bool answered: false
    readonly property int files: { // Of the task, to not talk about "the rest" when there is only one
        const job = FilesEngine.jobs.find(j => j.id === question.job);
        return Math.max(job?.count ?? 0, job?.progress?.nfiles ?? 0);
    }
    wide: exists ? 540 : 460

    function reply(choice) {
        if (answered) return;
        answered = true;
        FilesEngine.answer(question, choice, all.checked);
        close();
    }
    onAboutToHide: reply("cancel")

    title: {
        switch (question.what) {
        case "exists": return question.merge ? Translation.tr("The folder “%1” already exists").arg(question.to.n) : Translation.tr("“%1” already exists").arg(question.to.n);
        case "failed": return Translation.tr("There was a problem with “%1”").arg(question.from.n);
        case "notrash": return Translation.tr("“%1” can't go to the trash").arg(question.from.n);
        default: return Translation.tr("There isn't enough space");
        }
    }
    text: {
        const sentence = t => t.charAt(0).toUpperCase() + t.slice(1) + ".";
        switch (question.what) {
        case "exists":
            if (question.nested) return Translation.tr("Replacing it would delete the original, which is inside it.");
            return question.merge ? Translation.tr("If you combine them, what is already there stays, and you will be asked about the files that are repeated.")
                : Translation.tr("What you replace goes to the trash.");
        case "failed": return sentence(question.error);
        case "notrash": return Translation.tr("%1 Do you want to delete it permanently? This can't be undone.").arg(sentence(question.error));
        default: return Translation.tr("%1 are needed and %2 are free.").arg(FilesEngine.size(question.need)).arg(FilesEngine.size(question.free));
        }
    }

    component Card: Rectangle {
        id: card
        required property var file
        required property string label
        property bool newer: false
        Layout.fillWidth: true
        implicitHeight: 76
        radius: Appearance.rounding.normal
        color: Appearance.m3colors.m3surfaceContainerHighest
        RowLayout {
            anchors.fill: parent
            anchors.margins: 12
            spacing: 14
            Item {
                implicitWidth: 52
                implicitHeight: 52
                FileIcon {
                    anchors.centerIn: parent
                    visible: picture.status !== Image.Ready
                    size: 52
                    kind: card.file.k ?? "file"
                }
                Image {
                    id: picture
                    anchors.fill: parent
                    asynchronous: true
                    fillMode: Image.PreserveAspectFit
                    sourceSize: Qt.size(104, 104)
                    // Whoever loads it can't give up, and a server may never answer
                    source: card.file.k === "image" && !FilesEngine.isFar(card.file.u) ? card.file.u : ""
                }
            }
            ColumnLayout {
                Layout.fillWidth: true
                spacing: 2
                StyledText {
                    text: card.label
                    font.weight: Font.DemiBold
                    color: Appearance.colors.colOnSurface
                }
                StyledText {
                    Layout.fillWidth: true
                    elide: Text.ElideMiddle
                    textFormat: Text.PlainText
                    font.family: Appearance.font.family.main
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    color: Appearance.colors.colOnSurfaceVariant
                    text: Translation.tr("In %1").arg(card.file.p === "~" ? Translation.tr("Home") : card.file.p ?? "")
                }
                StyledText {
                    Layout.fillWidth: true
                    elide: Text.ElideRight
                    font.family: Appearance.font.family.main
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    color: Appearance.colors.colOnSurfaceVariant
                    text: (card.file.d ? "" : `${FilesEngine.size(card.file.s ?? 0)}  ·  `) + FilesEngine.date(card.file.t ?? 0, true)
                }
            }
            Rectangle {
                visible: card.newer
                implicitWidth: badge.implicitWidth + 16
                implicitHeight: 24
                radius: 12
                color: Appearance.colors.colSecondaryContainer
                StyledText {
                    id: badge
                    anchors.centerIn: parent
                    text: Translation.tr("Newer")
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    color: Appearance.colors.colOnSecondaryContainer
                }
            }
        }
    }

    Loader {
        Layout.fillWidth: true
        active: root.exists
        visible: active
        sourceComponent: ColumnLayout {
            spacing: 8
            Card {
                file: root.question.from
                label: Translation.tr("The one that arrives")
                newer: (root.question.from.t ?? 0) > (root.question.to.t ?? 0)
            }
            Card {
                file: root.question.to
                label: Translation.tr("The one that is there")
                newer: (root.question.to.t ?? 0) > (root.question.from.t ?? 0)
            }
        }
    }
    FilesCheck {
        id: all
        visible: root.files > 1 && root.question.what !== "nospace" && !(root.question.nested ?? false)
        Layout.fillWidth: true
        text: root.exists ? Translation.tr("Do the same with the rest") : Translation.tr("Do the same with the rest of the problems")
    }

    buttons: [
        FilesDialogButton {
            id: first
            main: true
            danger: root.question.what === "notrash"
            visible: !(root.question.nested ?? false)
            focus: visible && !danger && root.question.what !== "nospace"
            buttonText: ({ exists: root.question.merge ? Translation.tr("Combine") : Translation.tr("Replace"), failed: Translation.tr("Try again"),
                notrash: Translation.tr("Delete permanently"), nospace: Translation.tr("Try anyway") })[root.question.what]
            onClicked: root.reply(({ exists: root.question.merge ? "merge" : "replace", failed: "retry", notrash: "go", nospace: "go" })[root.question.what])
        },
        FilesDialogButton {
            visible: root.exists
            buttonText: Translation.tr("Keep both")
            onClicked: root.reply("both")
        },
        FilesDialogButton {
            visible: root.question.what !== "nospace"
            buttonText: Translation.tr("Skip")
            onClicked: root.reply("skip")
        },
        FilesDialogButton {
            focus: !first.focus
            buttonText: Translation.tr("Cancel")
            onClicked: root.reply("cancel")
        }
    ]
}
