pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/**
 * The check of the computer, in the order in which it is done: what it looks at by itself, sleeping and coming back, what only
 * a person can see and the report. Any part can be left out, and `liminal system check` remembers where it was.
 */
SettingPage {
    id: root
    title: Translation.tr("Check this computer")
    loading: root.info === null && root.error.length === 0
    errorSource: change

    property var info: null
    property string savedReport
    readonly property var job: root.info?.job ?? null
    readonly property bool looking: root.job?.kind === "auto"
    readonly property bool sleeping: !!root.job && !root.looking
    readonly property bool begun: root.info?.begun ?? false
    readonly property bool ended: root.info?.ended ?? false
    readonly property var results: [...(root.info?.slept ?? []), ...(root.info?.results ?? [])]
    readonly property var wrong: root.results.filter(r => r.state === "bad").concat(root.results.filter(r => r.state === "warn"))
    readonly property var fine: root.results.filter(r => r.state === "good")
    readonly property var unknown: root.results.filter(r => r.state === "none")
    readonly property var questions: (root.info?.questions ?? []).filter(q => q.open)
    readonly property bool slept: (root.info?.slept ?? []).some(r => r.id === "suspend")
    readonly property bool canSleep: root.info?.closed.suspend === null
    /** What was stopped by hand: it is said in its own row, so that nothing moves under the pointer. */
    readonly property string stopped: root.job || !root.info?.cut || root.info.cut.restarted ? "" : root.info.cut.kind
    /** The part that comes now: its button is the one that stands out. */
    readonly property string next: !root.ended ? "auto" : !root.slept && root.canSleep ? "suspend" : root.questions.some(q => !q.answer) ? "questions" : "report"

    Process {
        id: watcher
        running: true
        command: ["liminal", "system", "check", "watch"]
        stdout: SplitParser {
            onRead: line => root.info = JSON.parse(line)
        }
        onExited: if (root.info === null) root.error = Translation.tr("Something went wrong")
    }
    onErrorClosed: root.error = ""
    SystemCommand { id: change }
    SystemCommand {
        id: player
        onFailed: error => root.error = error
    }

    function start(kind: string, again: bool) {
        root.savedReport = "";
        change.ask(["liminal", "system", "check", "start", kind, ...(again ? ["--again"] : [])]);
    }

    /** Seconds left to change one's mind. */
    property int remaining: 0
    Timer {
        interval: 200
        repeat: true
        triggeredOnStart: true
        running: root.job?.phase === "countdown"
        onTriggered: root.remaining = Math.max(0, Math.ceil(root.job.until - Date.now() / 1000))
    }

    component Fold: SettingRow {
        id: fold
        property bool open: false
        clickable: true
        arrowSpace: false
        onClicked: fold.open = !fold.open
        Accessible.checkable: true
        Accessible.checked: fold.open
        MaterialSymbol {
            Layout.rightMargin: 4
            text: "keyboard_arrow_down"
            iconSize: 22
            color: Appearance.colors.colOnSurfaceVariant
            rotation: fold.open ? 180 : 0
        }
    }
    component Answer: SettingButton {
        id: answer
        required property var question
        required property string value
        readonly property bool chosen: answer.question.answer === answer.value
        symbol: answer.chosen ? "check" : ""
        primary: answer.chosen
        Accessible.role: Accessible.RadioButton
        Accessible.name: `${answer.question.title} ${answer.buttonText}`
        Accessible.checked: answer.chosen
        onClicked: change.ask(["liminal", "system", "check", "answer", answer.question.id, answer.value])
    }

    SettingNotice {
        icon: "restart_alt"
        text: {
            const cut = root.info?.cut;
            if (!cut?.restarted || root.job) return "";
            return cut.kind === "auto" ? Translation.tr("The computer was restarted while it was being checked. It can go on where it was.")
                : Translation.tr("The computer was restarted while it was being checked. It is written down in the report.");
        }
    }
    SettingNotice {
        icon: "usb"
        text: root.info?.live ? Translation.tr("You are using the USB stick. Suspending, hibernating, the speed of the disk, games and the NVIDIA driver can only be checked once it is installed.") : ""
    }

    SettingGroup {
        section: "auto"
        title: Translation.tr("What it checks by itself")
        SettingRow {
            icon: "fact_check"
            title: root.looking ? Translation.tr("Checking: %1").arg(root.job.name || Translation.tr("starting"))
                : root.ended ? (root.wrong.length > 0 ? Translation.tr("Finished. There is something to look at") : Translation.tr("Finished. Everything that could be checked works"))
                : Translation.tr("Graphics card, network, sound, disk and everything else")
            subtitle: root.looking ? Translation.tr("You can go on using the computer.")
                : root.stopped === "auto" ? Translation.tr("You stopped it halfway. What was already checked is kept.")
                : Translation.tr("It takes less than a minute and changes nothing. The camera and the microphone are tried for a second and nothing is recorded.")
            SettingButton {
                visible: root.looking
                buttonText: Translation.tr("Stop")
                onClicked: change.ask(["liminal", "system", "check", "stop"])
            }
            SettingButton {
                visible: !root.looking
                enabled: !root.job && !change.busy
                primary: root.next === "auto"
                buttonText: root.ended ? Translation.tr("Repeat") : root.begun ? Translation.tr("Continue") : Translation.tr("Start")
                onClicked: root.start("auto", root.ended)
            }
            below: [
                StyledProgressBar {
                    visible: root.looking
                    Layout.fillWidth: true
                    Layout.preferredHeight: 6
                    valueBarHeight: 6
                    value: root.looking ? root.job.done / root.job.of : 0
                    Accessible.role: Accessible.ProgressBar
                    Accessible.name: root.looking ? Translation.tr("Checking: %1").arg(root.job.name) : ""
                }
            ]
        }
    }

    SettingGroup {
        section: "results"
        visible: root.wrong.length > 0
        title: Translation.tr("To look at")
        Repeater {
            model: ScriptModel { values: root.wrong; objectProp: "id" }
            CheckRow {
                required property var modelData
                result: modelData
            }
        }
    }
    SettingGroup {
        visible: root.fine.length + root.unknown.length > 0
        title: Translation.tr("The rest")
        Fold {
            id: fineFold
            visible: root.fine.length > 0
            icon: "check_circle"
            title: Translation.tr("Works: %1").arg(root.fine.length)
            subtitle: fineFold.open ? "" : root.fine.map(r => r.title).join(", ")
        }
        Repeater {
            model: ScriptModel { values: fineFold.open ? root.fine : []; objectProp: "id" }
            CheckRow {
                required property var modelData
                result: modelData
            }
        }
        Fold {
            id: unknownFold
            visible: root.unknown.length > 0
            icon: "do_not_disturb_on"
            title: Translation.tr("Not there, or could not be checked: %1").arg(root.unknown.length)
            subtitle: unknownFold.open ? "" : root.unknown.map(r => r.title).join(", ")
        }
        Repeater {
            model: ScriptModel { values: unknownFold.open ? root.unknown : []; objectProp: "id" }
            CheckRow {
                required property var modelData
                result: modelData
            }
        }
    }

    SettingGroup {
        section: "sleep"
        title: Translation.tr("Sleep and come back")
        description: Translation.tr("It is where a new computer fails most. Save what you have open first.")
        component Nap: SettingRow {
            id: nap
            required property string kind
            property string about
            readonly property bool mine: root.job?.kind === nap.kind
            readonly property string closed: root.info?.closed[nap.kind] ?? ""
            subtitle: {
                if (!nap.mine) return nap.closed || (root.stopped === nap.kind ? Translation.tr("You stopped it before it ended.") + " " : "") + nap.about;
                const time = root.job.rounds > 1 ? " " + Translation.tr("Time %1 of %2.").arg(root.job.round).arg(root.job.rounds) : "";
                switch (root.job.phase) {
                case "countdown": return Translation.tr("The screen will turn off in %1 s.").arg(root.remaining) + time;
                case "checking": return Translation.tr("It has come back. Checking that everything goes on working…") + time;
                case "sleeping": return Translation.tr("Sleeping…") + time;
                }
                return Translation.tr("Getting ready…");
            }
            SettingButton {
                visible: nap.mine
                buttonText: Translation.tr("Stop")
                onClicked: change.ask(["liminal", "system", "check", "stop"])
            }
            SettingButton {
                visible: nap.kind === "hibernate" && nap.closed.length > 0 && !root.info.live
                buttonText: Translation.tr("Open")
                Accessible.name: `${buttonText}: ${Translation.tr("Hibernation")}`
                onClicked: Quickshell.execDetached(["liminal", "settings", "power/hibernation"])
            }
            SettingButton {
                visible: !nap.mine && (nap.kind === "suspend" || nap.closed.length === 0)
                enabled: !root.job && !change.busy && nap.closed.length === 0
                primary: enabled && root.next === nap.kind
                buttonText: (root.info?.slept ?? []).some(r => r.id === nap.kind) ? Translation.tr("Repeat") : Translation.tr("Try")
                Accessible.name: `${buttonText}: ${nap.title}`
                onClicked: root.start(nap.kind, false)
            }
        }
        Nap {
            kind: "suspend"
            icon: "bedtime"
            title: Translation.tr("Suspend twice")
            about: Translation.tr("The screen turns off and comes back by itself half a minute later, two times. Do not touch anything until the second one. If it does not come back in two minutes, press the power button.")
        }
        Nap {
            kind: "hibernate"
            icon: "mode_standby"
            title: Translation.tr("Hibernate")
            about: Translation.tr("The computer turns off completely. Turn it on with its button: everything has to be as you left it.")
        }
    }

    SettingGroup {
        section: "questions"
        title: Translation.tr("What only you can see")
        description: Translation.tr("Answer those you want. If something is not at hand, leave it for another day.")
        Repeater {
            model: ScriptModel { values: root.questions; objectProp: "id" }
            SettingRow {
                id: question
                required property var modelData
                readonly property var places: ({ hdr: "displays", printing: "printers" })
                icon: ({ suspend: "bedtime", hibernate: "mode_standby", image: "monitor", speakers: "volume_up", hdr: "hdr_on", printing: "print", controller: "sports_esports", game: "stadia_controller" })[question.modelData.id]
                title: question.modelData.title
                subtitle: question.modelData.text
                SettingButton {
                    visible: question.modelData.id === "speakers"
                    enabled: !player.busy
                    symbol: "play_arrow"
                    buttonText: Translation.tr("Play")
                    onClicked: player.ask(["liminal", "system", "check", "play"])
                }
                SettingButton {
                    visible: question.modelData.id in question.places
                    buttonText: Translation.tr("Open")
                    Accessible.name: `${buttonText}: ${question.title}`
                    onClicked: Quickshell.execDetached(["liminal", "settings", question.places[question.modelData.id]])
                }
                below: [
                    Flow {
                        Layout.fillWidth: true
                        Layout.leftMargin: 38 // Under the text
                        spacing: 6
                        Answer { question: question.modelData; value: "yes"; buttonText: Translation.tr("Yes") }
                        Answer { question: question.modelData; value: "no"; buttonText: Translation.tr("No") }
                        Answer { question: question.modelData; value: "skip"; buttonText: Translation.tr("I cannot try it") }
                    }
                ]
            }
        }
    }

    SettingGroup {
        section: "report"
        title: Translation.tr("Report")
        SettingRow {
            icon: "description"
            title: Translation.tr("What has been found, in one text")
            subtitle: Translation.tr("You read it before saving it. It does not carry names, networks, addresses or serial numbers, and it is not sent anywhere.")
            SettingButton {
                enabled: root.begun && !root.job
                primary: enabled && root.next === "report"
                buttonText: Translation.tr("See the report…")
                onClicked: report.start()
            }
        }
        SettingNotice {
            Layout.margins: 8
            icon: "check_circle"
            text: root.savedReport.length > 0 ? Translation.tr("Saved in %1").arg(root.savedReport) : ""
            SettingButton {
                buttonText: Translation.tr("Show in folder")
                onClicked: Quickshell.execDetached(["liminal", "files", "open", "--select", "--", root.savedReport])
            }
        }
    }
    ErrorReportDialog {
        id: report
        title: Translation.tr("Check of this computer")
        waiting: Translation.tr("Writing the report…")
        writer: ["liminal", "system", "check", "report"]
        saver: ["liminal", "system", "check", "save"]
        onSaved: path => root.savedReport = path
    }
}
