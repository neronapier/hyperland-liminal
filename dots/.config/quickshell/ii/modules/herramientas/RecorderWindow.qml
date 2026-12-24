pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import QtMultimedia
import Quickshell
import Quickshell.Services.Pipewire
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.archivos
import qs.modules.settings.system
import qs.services

/** Records with the microphone, and keeps what has been recorded at hand to listen to it. */
ToolWindow {
    id: root
    title: Translation.tr("Sound Recorder")
    width: 460
    height: 620
    minimumWidth: 340
    minimumHeight: 420

    readonly property bool recording: recorder.recorderState !== MediaRecorder.StoppedState
    readonly property bool paused: recorder.recorderState === MediaRecorder.PausedState
    readonly property bool any: devices.audioInputs.length > 0
    property var takes: []
    property string playing
    property var levels: []

    MediaDevices { id: devices }
    CaptureSession {
        audioInput: root.recording || root.starting ? input : null
        recorder: MediaRecorder {
            id: recorder
            quality: MediaRecorder.HighQuality
            mediaFormat {
                fileFormat: MediaFormat.Ogg
                audioCodec: MediaFormat.AudioCodec.Opus
            }
            onRecorderStateChanged: {
                if (recorderState !== MediaRecorder.StoppedState) root.starting = false;
                else root.load();
            }
            onErrorOccurred: (error, text) => {
                root.starting = false;
                console.warn(text);
                root.toast.show(Translation.tr("The sound could not be recorded"), true);
            }
        }
    }
    AudioInput { id: input }
    property bool starting: false

    PwNodePeakMonitor {
        id: peak
        node: Pipewire.defaultAudioSource
        enabled: root.recording && !root.paused
    }
    Timer {
        interval: 60
        repeat: true
        running: root.recording && !root.paused
        onTriggered: root.levels = [...root.levels, peak.peak].slice(-80)
    }

    SystemCommand {
        id: folder
        onFailed: error => root.toast.show(root.sentence(error), true)
    }
    function load() {
        folder.ask(["liminal", "recorder", "list", "sounds"], "", r => root.takes = r.takes);
    }
    Component.onCompleted: root.load()

    function record() {
        if (root.recording) {
            recorder.stop();
            return;
        }
        if (!root.any || folder.busy) return;
        root.stop();
        folder.ask(["liminal", "recorder", "list", "sounds"], "", r => {
            root.levels = [];
            root.starting = true;
            recorder.outputLocation = r.nextUri;
            recorder.record();
        });
    }
    function togglePause() {
        if (root.paused) recorder.record();
        else if (root.recording) recorder.pause();
    }
    function leave(): bool {
        if (root.recording) recorder.stop();
        return true;
    }
    function clock(ms: real): string {
        const s = Math.floor(ms / 1000), m = Math.floor(s / 60), two = n => `${n}`.padStart(2, "0");
        return m >= 60 ? `${Math.floor(m / 60)}:${two(m % 60)}:${two(s % 60)}` : `${m}:${two(s % 60)}`;
    }

    MediaPlayer {
        id: player
        audioOutput: AudioOutput {}
        onErrorOccurred: {
            root.playing = "";
            root.toast.show(Translation.tr("This recording cannot be played"), true);
        }
        onMediaStatusChanged: if (mediaStatus === MediaPlayer.EndOfMedia) root.stop()
    }
    function play(take: var) {
        if (root.playing === take.path) {
            player.playbackState === MediaPlayer.PlayingState ? player.pause() : player.play();
            return;
        }
        player.source = take.uri;
        root.playing = take.path;
        player.play();
    }
    function stop() {
        player.stop();
        player.source = "";
        root.playing = "";
    }
    function remove(take: var) {
        if (root.playing === take.path) root.stop();
        folder.ask(["liminal", "view", "trash", "--", take.uri], "", () => {
            root.load();
            root.toast.show(Translation.tr("“%1” is in the trash").arg(take.name));
        });
    }
    function rename(take: var) {
        renamer.take = take;
        renamer.error = "";
        nameField.text = take.name;
        renamer.open();
        nameField.focusInput();
    }
    SettingDialog {
        id: renamer
        property var take: null
        title: Translation.tr("Rename the recording")
        acceptText: Translation.tr("Rename")
        acceptEnabled: nameField.text.trim() !== ""
        busy: renaming.busy
        onAccepted: renaming.ask(["liminal", "recorder", "rename", "--", take.uri, nameField.text])
        SettingField {
            id: nameField
            label: Translation.tr("Name")
            onAccepted: renamer.submit()
        }
        SystemCommand {
            id: renaming
            onDone: {
                renamer.close();
                root.stop();
                root.load();
            }
            onFailed: error => renamer.error = root.sentence(error)
        }
    }

    Shortcut { sequence: "Ctrl+R"; onActivated: root.record() }
    Shortcut { sequence: "Ctrl+P"; enabled: root.recording; onActivated: root.togglePause() }
    Shortcut { sequence: "Escape"; enabled: !renamer.visible && !root.recording; onActivated: root.close() }

    actions: SettingButton {
        symbol: "folder_open"
        tip: Translation.tr("Show in its folder")
        enabled: root.takes.length > 0
        onClicked: folder.ask(["liminal", "files", "open", "--select", "--", root.takes[0].path])
    }

    ColumnLayout {
        anchors { fill: parent; margins: 8; topMargin: 0 }
        spacing: 8

        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 214
            radius: Appearance.rounding.normal
            color: Appearance.m3colors.m3surfaceContainerLow

            ColumnLayout {
                anchors { fill: parent; margins: 16 }
                spacing: 10
                StyledText {
                    Layout.alignment: Qt.AlignHCenter
                    text: root.clock(recorder.duration * (root.recording ? 1 : 0))
                    font.pixelSize: 38
                    font.family: Appearance.font.family.numbers
                    font.features: ({ "tnum": 1 })
                    color: root.recording ? Appearance.colors.colOnSurface : Appearance.colors.colOnSurfaceVariant
                }
                Item {
                    Layout.fillWidth: true
                    Layout.fillHeight: true
                    Row {
                        id: waves
                        anchors.centerIn: parent
                        visible: root.recording
                        height: parent.height
                        spacing: 2
                        Repeater {
                            model: Math.min(80, Math.floor(waves.parent.width / 5))
                            Rectangle {
                                required property int index
                                readonly property real level: root.levels[root.levels.length - waves.children.length + 1 + index] ?? 0
                                anchors.verticalCenter: parent.verticalCenter
                                width: 3
                                height: Math.max(3, Math.min(1, Math.sqrt(level)) * waves.height)
                                radius: 1.5
                                color: root.paused ? Appearance.colors.colOutline : Appearance.colors.colPrimary
                            }
                        }
                    }
                    StyledText {
                        anchors.centerIn: parent
                        width: parent.width
                        visible: !root.recording
                        horizontalAlignment: Text.AlignHCenter
                        wrapMode: Text.Wrap
                        text: root.any ? devices.defaultAudioInput.description : Translation.tr("There is no microphone. Connect one to record.")
                        color: Appearance.colors.colOnSurfaceVariant
                    }
                }
                RowLayout {
                    Layout.alignment: Qt.AlignHCenter
                    spacing: 10
                    SettingButton {
                        visible: root.recording
                        implicitHeight: 48
                        implicitWidth: 48
                        colBackground: Appearance.colors.colSecondaryContainer
                        symbol: root.paused ? "play_arrow" : "pause"
                        tip: root.paused ? Translation.tr("Continue") : Translation.tr("Pause")
                        onClicked: root.togglePause()
                    }
                    SettingButton {
                        implicitHeight: 48
                        primary: true
                        focus: true
                        enabled: root.any
                        symbol: root.recording ? "stop" : "mic"
                        buttonText: root.recording ? Translation.tr("Stop") : Translation.tr("Record")
                        onClicked: root.record()
                    }
                }
            }
        }

        Rectangle {
            Layout.fillWidth: true
            Layout.fillHeight: true
            radius: Appearance.rounding.normal
            color: Appearance.m3colors.m3surfaceContainerLow
            clip: true
            StyledText {
                anchors.centerIn: parent
                width: parent.width - 60
                visible: root.takes.length === 0
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                text: Translation.tr("Your recordings will appear here")
                color: Appearance.colors.colOnSurfaceVariant
            }
            StyledListView {
                id: list
                anchors { fill: parent; margins: 6 }
                popin: false
                model: ScriptModel {
                    values: root.takes
                    objectProp: "path"
                }
                delegate: Item {
                    id: line
                    required property var modelData
                    readonly property bool current: root.playing === modelData.path
                    width: ListView.view.width
                    implicitHeight: current ? 92 : 58
                    Rectangle {
                        anchors.fill: parent
                        radius: Appearance.rounding.small
                        color: line.current ? Appearance.m3colors.m3surfaceContainerHigh : "transparent"
                    }
                    ColumnLayout {
                        anchors { fill: parent; leftMargin: 8; rightMargin: 6; topMargin: 4; bottomMargin: 4 }
                        spacing: 0
                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8
                            SettingButton {
                                readonly property bool on: line.current && player.playbackState === MediaPlayer.PlayingState
                                symbol: on ? "pause" : "play_arrow"
                                tip: on ? Translation.tr("Pause") : Translation.tr("Play")
                                enabled: !root.recording
                                onClicked: root.play(line.modelData)
                            }
                            ColumnLayout {
                                Layout.fillWidth: true
                                spacing: 0
                                StyledText {
                                    Layout.fillWidth: true
                                    text: line.modelData.name
                                    textFormat: Text.PlainText
                                    elide: Text.ElideRight
                                    color: Appearance.colors.colOnSurface
                                }
                                StyledText {
                                    text: Translation.locale.toString(new Date(line.modelData.when * 1000), "d MMM yyyy, HH:mm")
                                    font.pixelSize: Appearance.font.pixelSize.smaller
                                    color: Appearance.colors.colOnSurfaceVariant
                                }
                            }
                            SettingButton { symbol: "edit"; tip: Translation.tr("Rename"); onClicked: root.rename(line.modelData) }
                            SettingButton { symbol: "delete"; tip: Translation.tr("Move to the trash"); onClicked: root.remove(line.modelData) }
                        }
                        RowLayout {
                            visible: line.current
                            Layout.fillWidth: true
                            Layout.leftMargin: 10
                            Layout.rightMargin: 10
                            spacing: 10
                            StyledSlider {
                                Layout.fillWidth: true
                                configuration: StyledSlider.Configuration.XS
                                usePercentTooltip: false
                                tooltipContent: root.clock(value)
                                stopIndicatorValues: []
                                from: 0
                                to: Math.max(1, player.duration)
                                value: player.position
                                onMoved: player.position = value
                            }
                            StyledText {
                                text: `${root.clock(player.position)} / ${root.clock(player.duration)}`
                                font.pixelSize: Appearance.font.pixelSize.smaller
                                font.features: ({ "tnum": 1 })
                                color: Appearance.colors.colOnSurfaceVariant
                            }
                        }
                    }
                }
            }
        }
    }
}
