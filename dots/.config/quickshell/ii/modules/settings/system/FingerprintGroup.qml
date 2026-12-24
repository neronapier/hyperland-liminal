pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** The fingers that unlock the screen. Without a reader there is nothing here. */
SettingGroup {
    id: root
    section: "fingerprint"
    visible: root.info?.reader ?? false
    title: Translation.tr("Fingerprint")
    description: Translation.tr("Unlocks the screen. The password always works too, and it is still needed when turning on the computer.")

    readonly property var info: status.result ?? null
    readonly property var fingers: root.info?.fingers ?? []
    readonly property var names: ({
        "right-thumb": Translation.tr("Right thumb"),
        "right-index-finger": Translation.tr("Right index finger"),
        "right-middle-finger": Translation.tr("Right middle finger"),
        "right-ring-finger": Translation.tr("Right ring finger"),
        "right-little-finger": Translation.tr("Right little finger"),
        "left-thumb": Translation.tr("Left thumb"),
        "left-index-finger": Translation.tr("Left index finger"),
        "left-middle-finger": Translation.tr("Left middle finger"),
        "left-ring-finger": Translation.tr("Left ring finger"),
        "left-little-finger": Translation.tr("Left little finger")
    })
    /** Those that can still be added, the usual ones first. */
    readonly property var free: ["right-index-finger", "left-index-finger", ...Object.keys(root.names)]
        .filter((f, i, all) => all.indexOf(f) === i && !root.fingers.includes(f))

    function look() {
        status.ask(["liminal", "system", "fingerprint"]);
    }

    actions: [
        SettingButton {
            visible: root.fingers.length > 0
            buttonText: Translation.tr("Try it")
            onClicked: touch.start("")
        },
        SettingButton {
            visible: (root.info?.ready ?? false) && root.free.length > 0
            symbol: "add"
            buttonText: Translation.tr("Add a finger")
            onClicked: choosing.open()
        }
    ]

    SystemCommand {
        id: status
        Component.onCompleted: root.look()
    }
    SystemCommand {
        id: removing
        onDone: root.look()
        onFailed: root.look()
    }
    PackageJob {
        id: job
        onExited: root.look()
    }

    SettingRow {
        visible: !(root.info?.ready ?? false)
        icon: "fingerprint"
        title: Translation.tr("Fingerprint reader")
        subtitle: root.info?.installed ? Translation.tr("The reader does not answer. Restart the computer; if it stays the same, it is not compatible.")
            : Translation.tr("To use it, a small program has to be installed")
        SettingButton {
            visible: !(root.info?.installed ?? true)
            enabled: !job.busy
            buttonText: Translation.tr("Install")
            onClicked: job.install(["fprintd"], false)
        }
    }
    PackageProgress { job: job }
    StyledText {
        visible: (root.info?.ready ?? false) && root.fingers.length === 0
        Layout.fillWidth: true
        Layout.margins: 16
        text: Translation.tr("There is no finger added yet")
        color: Appearance.colors.colOnSurfaceVariant
    }
    Repeater {
        model: ScriptModel { values: root.fingers }
        SettingRow {
            id: row
            required property string modelData
            icon: "fingerprint"
            title: root.names[row.modelData]
            SettingButton {
                symbol: "delete"
                danger: true
                enabled: !removing.busy
                tip: Translation.tr("Forget this finger")
                onClicked: removing.ask(["liminal", "system", "fingerprint", "remove", row.modelData])
            }
        }
    }
    SettingNotice {
        Layout.margins: 8
        error: true
        text: removing.error
        SettingButton {
            symbol: "close"
            tip: Translation.tr("Close")
            onClicked: removing.error = ""
        }
    }

    SettingPicker {
        id: choosing
        title: Translation.tr("Which finger?")
        value: root.free[0]
        items: root.free.map(f => ({ name: root.names[f], value: f }))
        property string chosen
        onPicked: finger => choosing.chosen = finger
        // On closing it gives the keyboard back to what had it, and would take it from the other.
        onClosed: {
            if (choosing.chosen.length === 0) return;
            touch.start(choosing.chosen);
            choosing.chosen = "";
        }
    }

    /** Adding a finger, or trying those that there are. */
    SettingDialog {
        id: touch
        /** Empty to try them. */
        property string finger
        property string event
        property int step: 0
        property int steps: 0
        readonly property bool finished: touch.event === "done"
        readonly property bool wrong: ["unknown", "retry", "short", "fast", "center", "lift"].includes(touch.event)

        function start(finger: string) {
            touch.finger = finger;
            touch.open();
            touch.again();
        }
        function again() {
            touch.event = touch.error = "";
            touch.step = touch.steps = 0;
            reader.exec(["liminal", "system", "fingerprint", ...(touch.finger.length > 0 ? ["add", touch.finger] : ["test"])]);
        }

        title: touch.finger.length > 0 ? root.names[touch.finger] : Translation.tr("Try the fingerprint")
        cancelText: touch.finished ? Translation.tr("Done") : Translation.tr("Cancel")
        showAccept: touch.error.length > 0 && !reader.running
        acceptText: Translation.tr("Try again")
        onAccepted: touch.again()
        // fprintd lets go of the reader when whoever was using it ends.
        onClosed: reader.running = false

        Process {
            id: reader
            stdout: SplitParser {
                onRead: line => {
                    let said;
                    try {
                        said = JSON.parse(line);
                    } catch (e) {
                        return;
                    }
                    touch.event = said.event;
                    touch.step = said.step;
                    touch.steps = said.steps;
                    if (touch.wrong) shake.restart();
                }
            }
            stderr: StdioCollector { id: complaint }
            onExited: code => {
                root.look();
                if (code === 0 || !touch.opened) return;
                const text = complaint.text.trim().split("\n").pop().replace(/^liminal: /, "");
                touch.event = "";
                touch.error = text.length > 0 ? text.charAt(0).toUpperCase() + text.slice(1) : Translation.tr("Something went wrong");
            }
        }

        Item {
            Layout.alignment: Qt.AlignHCenter
            Layout.topMargin: 8
            implicitWidth: 112
            implicitHeight: 112
            CircularProgress {
                anchors.centerIn: parent
                implicitSize: 112
                lineWidth: 5
                animationDuration: 250
                value: touch.finished ? 1 : touch.steps > 0 ? touch.step / touch.steps : 0
                colPrimary: Appearance.colors.colPrimary
            }
            MaterialSymbol {
                id: mark
                anchors.centerIn: parent
                text: touch.finished ? "check" : "fingerprint"
                iconSize: 56
                color: touch.wrong || touch.error.length > 0 ? Appearance.colors.colError : touch.finished ? Appearance.colors.colPrimary : Appearance.colors.colOnSurfaceVariant
                SequentialAnimation {
                    id: shake
                    NumberAnimation { target: mark; property: "anchors.horizontalCenterOffset"; to: 6; duration: 50 }
                    NumberAnimation { target: mark; property: "anchors.horizontalCenterOffset"; to: -6; duration: 80 }
                    NumberAnimation { target: mark; property: "anchors.horizontalCenterOffset"; to: 0; duration: 60; easing.type: Easing.OutCubic }
                }
            }
        }
        StyledText {
            Layout.fillWidth: true
            Layout.minimumHeight: 44
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurface
            Accessible.role: Accessible.AlertMessage
            Accessible.name: text
            // With the finger on the reader, nobody goes looking for it with the keyboard
            onTextChanged: if (touch.visible && text.length > 0) Accessible.announce(text, Accessible.Assertive)
            text: {
                const swipe = root.info?.swipe ?? false;
                switch (touch.event) {
                case "ready": return touch.finger.length === 0 ? Translation.tr("Put on the reader a finger that you have added")
                    : swipe ? Translation.tr("Swipe the finger over the reader, without hurry") : Translation.tr("Put the finger on the reader and lift it");
                case "passed": return swipe ? Translation.tr("Good. Swipe it again.") : Translation.tr("Good. Lift it and put it again, moving it a little.");
                case "unknown": return Translation.tr("It is not one of those added. Try again.");
                case "retry": return Translation.tr("It could not be read. Try again.");
                case "short": return Translation.tr("Too short. Swipe the whole fingertip.");
                case "fast": return Translation.tr("Too fast. Leave the finger a moment longer.");
                case "center": return Translation.tr("Put the finger in the middle of the reader");
                case "lift": return Translation.tr("Lift the finger and put it again");
                case "done": return touch.finger.length > 0 ? Translation.tr("Finger added. From now on it unlocks the screen.") : Translation.tr("Recognized: the screen would be unlocked");
                }
                return touch.error.length > 0 ? "" : Translation.tr("Preparing the reader…");
            }
        }
    }
}
