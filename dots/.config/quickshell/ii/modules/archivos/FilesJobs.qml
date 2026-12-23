pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * What is being copied, moved or compressed.
 */
Column {
    id: root
    width: 380
    spacing: 8

    function title(job) {
        const n = FilesEngine.count(job.progress?.nfiles || job.count);
        switch (job.kind) {
        case "copy": case "duplicate": return Translation.tr("Copying %1").arg(n);
        case "paste": case "drop": case "move": return Translation.tr("Transferring %1").arg(n);
        case "trash": return Translation.tr("Moving %1 to the trash").arg(n);
        case "delete": case "empty": return Translation.tr("Deleting %1").arg(n);
        case "restore": return Translation.tr("Restoring %1").arg(n);
        case "compress": return Translation.tr("Compressing");
        case "extract": return Translation.tr("Extracting");
        case "undo": return Translation.tr("Undoing");
        case "redo": return Translation.tr("Redoing");
        }
        return Translation.tr("Working");
    }

    Repeater {
        model: FilesEngine.jobs.length
        Rectangle {
            id: card
            required property int index
            readonly property var job: FilesEngine.jobs[index] ?? null
            readonly property var progress: job?.progress ?? null
            readonly property bool counting: progress === null || progress.phase === "count"
            readonly property bool byBytes: (progress?.total ?? 0) > 0
            readonly property real done: !progress ? 0 : byBytes ? progress.bytes / progress.total : progress.nfiles > 0 ? progress.files / progress.nfiles : 0
            readonly property bool waiting: job !== null && FilesEngine.asking.some(q => q.job === job.id)
            // The ones that end at once are not worth it
            property bool ripe: false
            Timer {
                interval: 500
                running: true
                onTriggered: card.ripe = true
            }
            visible: ripe && job !== null
            width: root.width
            height: body.implicitHeight + 28
            radius: Appearance.rounding.normal
            color: Appearance.m3colors.m3surfaceContainerHigh
            border.width: 1
            border.color: Appearance.colors.colOutlineVariant
            StyledRectangularShadow {
                target: card
                z: -1
            }
            MouseArea { anchors.fill: parent } // What is behind doesn't notice

            ColumnLayout {
                id: body
                anchors.left: parent.left
                anchors.right: parent.right
                anchors.top: parent.top
                anchors.margins: 14
                spacing: 8
                RowLayout {
                    spacing: 4
                    StyledText {
                        Layout.fillWidth: true
                        text: card.job ? root.title(card.job) + (card.job.to ? " " + Translation.tr("to %1").arg(card.job.to) : "") : ""
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        font.weight: Font.DemiBold
                        font.family: Appearance.font.family.main
                        color: Appearance.colors.colOnSurface
                    }
                    FilesButton {
                        implicitWidth: 30
                        implicitHeight: 30
                        enabled: !(card.job?.stopping ?? false)
                        symbol: card.job?.paused ? "play_arrow" : "pause"
                        fill: true
                        tip: card.job?.paused ? Translation.tr("Resume") : Translation.tr("Pause")
                        onClicked: FilesEngine.pause(card.job.id, !card.job.paused)
                    }
                    FilesButton {
                        implicitWidth: 30
                        implicitHeight: 30
                        enabled: !(card.job?.stopping ?? false)
                        symbol: "close"
                        tip: Translation.tr("Cancel")
                        onClicked: FilesEngine.cancel(card.job.id)
                    }
                }
                StyledProgressBar {
                    Layout.fillWidth: true
                    visible: !card.counting
                    value: Math.max(0, Math.min(1, card.done))
                    opacity: card.job?.paused ? 0.5 : 1
                }
                StyledIndeterminateProgressBar {
                    Layout.fillWidth: true
                    visible: card.counting && !card.waiting
                }
                StyledText {
                    Layout.fillWidth: true
                    text: card.progress?.name ?? ""
                    visible: text !== ""
                    textFormat: Text.PlainText
                    elide: Text.ElideMiddle
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    font.family: Appearance.font.family.main
                    color: Appearance.colors.colOnSurfaceVariant
                }
                StyledText {
                    Layout.fillWidth: true
                    elide: Text.ElideRight
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    font.family: Appearance.font.family.main
                    font.features: { "tnum": 1 }
                    color: Appearance.colors.colOnSurfaceVariant
                    text: {
                        const p = card.progress;
                        if (!p || card.job?.stopping) return card.job?.stopping ? Translation.tr("Cancelling…") : Translation.tr("Preparing…");
                        if (card.waiting) return Translation.tr("Waiting for your answer");
                        if (card.job.paused) return Translation.tr("Paused");
                        if (p.phase === "count") return Translation.tr("Counting files…");
                        if (p.phase === "flush") return Translation.tr("Finishing writing to the disk…");
                        if (!card.byBytes) return Translation.tr("%1 of %2").arg(p.files).arg(p.nfiles);
                        const parts = [Translation.tr("%1 of %2").arg(FilesEngine.size(p.bytes)).arg(FilesEngine.size(p.total))];
                        if (p.speed) parts.push(`${FilesEngine.size(p.speed)}/s`, FilesEngine.timeLeft(p.left));
                        return parts.join("  ·  ");
                    }
                }
            }
        }
    }
}
