pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import QtMultimedia
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** Photos and videos with the camera. They go to «Cámara», in the folders of pictures and videos. */
ToolWindow {
    id: root
    title: Translation.tr("Camera")
    width: 900
    height: 640
    minimumWidth: 420
    minimumHeight: 360

    property bool video: false
    property bool mirrored: true
    readonly property bool recording: recorder.recorderState !== MediaRecorder.StoppedState
    property var last: null
    property int countdown: 0
    property int delay: 0

    MediaDevices { id: devices }
    property int chosen: 0
    readonly property var device: devices.videoInputs[root.chosen] ?? devices.defaultVideoInput
    readonly property bool any: devices.videoInputs.length > 0

    CaptureSession {
        id: session
        camera: Camera {
            id: camera
            cameraDevice: root.device
            active: root.any && root.visible
        }
        // Only while it is needed: the microphone in use is seen in the bar
        audioInput: root.video && devices.audioInputs.length > 0 ? microphone.createObject(root) : null
        imageCapture: ImageCapture {
            id: shot
            onImageSaved: root.saved()
            onErrorOccurred: (id, error, text) => {
                console.warn(text);
                root.toast.show(Translation.tr("The photo could not be saved"), true);
            }
        }
        recorder: MediaRecorder {
            id: recorder
            quality: MediaRecorder.HighQuality
            mediaFormat {
                fileFormat: MediaFormat.MPEG4
                videoCodec: MediaFormat.VideoCodec.H264
                audioCodec: MediaFormat.AudioCodec.AAC
            }
            onRecorderStateChanged: if (recorderState === MediaRecorder.StoppedState && error === MediaRecorder.NoError) root.saved()
            onErrorOccurred: (error, text) => {
                console.warn(text);
                root.toast.show(Translation.tr("The video could not be recorded"), true);
            }
        }
        videoOutput: view
    }
    Component {
        id: microphone
        AudioInput {}
    }

    SystemCommand {
        id: folder
        onFailed: error => root.toast.show(root.sentence(error), true)
    }
    function saved() {
        folder.ask(["liminal", "recorder", "list", root.video ? "videos" : "photos"], "", r => root.last = r.takes[0] ?? null);
    }
    onVideoChanged: root.saved()
    Component.onCompleted: root.saved()

    function shoot() {
        if (!root.any || camera.error !== Camera.NoError || folder.busy) return;
        if (root.recording) {
            recorder.stop();
            return;
        }
        if (root.countdown > 0) {
            root.countdown = 0;
            return;
        }
        if (root.delay > 0) root.countdown = root.delay;
        else root.now();
    }
    function now() {
        folder.ask(["liminal", "recorder", "list", root.video ? "videos" : "photos"], "", r => {
            if (root.video) {
                recorder.outputLocation = r.nextUri;
                recorder.record();
            } else {
                shot.captureToFile(r.next);
                flash.restart();
            }
        });
    }
    Timer {
        interval: 1000
        repeat: true
        running: root.countdown > 0
        onTriggered: if (--root.countdown === 0) root.now()
    }
    function leave(): bool {
        if (root.recording) recorder.stop();
        return true;
    }
    function clock(ms: int): string {
        const s = Math.floor(ms / 1000);
        return `${Math.floor(s / 60)}:${`${s % 60}`.padStart(2, "0")}`;
    }

    Shortcut { sequences: ["Space", "Return", "Enter"]; enabled: !root.onButton; onActivated: root.shoot() }
    Shortcut { sequence: "V"; enabled: !root.recording; onActivated: root.video = !root.video }
    Shortcut { sequence: "Escape"; onActivated: root.countdown > 0 ? root.countdown = 0 : root.close() }

    actions: [
        SettingButton {
            visible: devices.videoInputs.length > 1
            enabled: !root.recording
            symbol: "cameraswitch"
            tip: Translation.tr("Use another camera")
            onClicked: root.chosen = (root.chosen + 1) % devices.videoInputs.length
        },
        SettingButton {
            symbol: "flip"
            tip: root.mirrored ? Translation.tr("See yourself as others see you") : Translation.tr("See yourself as in a mirror")
            colBackground: root.mirrored ? Appearance.colors.colSecondaryContainer : "transparent"
            onClicked: root.mirrored = !root.mirrored
        },
        SettingButton {
            enabled: !root.recording
            symbol: root.delay === 0 ? "timer_off" : root.delay === 3 ? "timer_3" : "timer_10"
            tip: root.delay === 0 ? Translation.tr("No countdown") : Translation.tr("%1 s countdown").arg(root.delay)
            onClicked: root.delay = root.delay === 0 ? 3 : root.delay === 3 ? 10 : 0
        }
    ]

    Rectangle {
        anchors { fill: parent; margins: 8; topMargin: 0 }
        radius: Appearance.rounding.normal
        color: Appearance.m3colors.m3surfaceContainerLow
        clip: true

        VideoOutput {
            id: view
            anchors { fill: parent; bottomMargin: 92 }
            visible: root.any && camera.error === Camera.NoError
            fillMode: VideoOutput.PreserveAspectFit
            transform: Scale {
                origin.x: view.width / 2
                xScale: root.mirrored ? -1 : 1
            }
        }
        Rectangle {
            id: light
            anchors.fill: view
            color: "white"
            opacity: 0
            SequentialAnimation {
                id: flash
                PropertyAction { target: light; property: "opacity"; value: 0.7 }
                NumberAnimation { target: light; property: "opacity"; to: 0; duration: 260; easing.type: Easing.OutCubic }
            }
        }
        StyledText {
            anchors.centerIn: view
            visible: root.countdown > 0
            text: root.countdown
            font.pixelSize: 120
            font.family: Appearance.font.family.title
            color: "white"
            style: Text.Outline
            styleColor: Qt.rgba(0, 0, 0, 0.4)
        }
        Item {
            anchors.fill: view
            PagePlaceholder {
                shown: !root.any || camera.error !== Camera.NoError
                icon: "videocam_off"
                title: root.any ? Translation.tr("The camera is not available") : Translation.tr("There is no camera")
                description: root.any ? Translation.tr("Another program may be using it. Close it and open this window again.") : Translation.tr("Connect one and it will appear here. Some laptops have a switch or a key that turns it off.")
            }
        }
        Rectangle {
            visible: root.recording
            anchors { top: parent.top; horizontalCenter: parent.horizontalCenter; topMargin: 14 }
            implicitWidth: time.implicitWidth + 44
            implicitHeight: 34
            radius: height / 2
            color: ColorUtils.transparentize(Appearance.m3colors.m3scrim, 0.35)
            Rectangle {
                anchors { left: parent.left; leftMargin: 14; verticalCenter: parent.verticalCenter }
                width: 10
                height: 10
                radius: 5
                color: "#ff5449"
            }
            StyledText {
                id: time
                anchors { right: parent.right; rightMargin: 14; verticalCenter: parent.verticalCenter }
                text: root.clock(recorder.duration)
                font.features: ({ "tnum": 1 })
                color: "white"
            }
        }

        Item {
            anchors { left: parent.left; right: parent.right; bottom: parent.bottom }
            height: 92
            Row {
                anchors { left: parent.left; leftMargin: 20; verticalCenter: parent.verticalCenter }
                spacing: 2
                SettingButton {
                    enabled: !root.recording
                    symbol: "photo_camera"
                    tip: Translation.tr("Photo")
                    colBackground: !root.video ? Appearance.colors.colSecondaryContainer : "transparent"
                    onClicked: root.video = false
                }
                SettingButton {
                    enabled: !root.recording
                    symbol: "videocam"
                    tip: Translation.tr("Video")
                    colBackground: root.video ? Appearance.colors.colSecondaryContainer : "transparent"
                    onClicked: root.video = true
                }
            }
            RippleButton {
                id: shutter
                anchors.centerIn: parent
                implicitWidth: 64
                implicitHeight: 64
                buttonRadius: 32
                activeFocusOnTab: true
                visible: root.any && camera.error === Camera.NoError
                colBackground: Appearance.colors.colPrimary
                colBackgroundHover: Appearance.colors.colPrimaryHover
                colRipple: Appearance.colors.colPrimaryActive
                scale: down ? 0.95 : 1
                Behavior on scale {
                    NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
                }
                Accessible.name: tip.text
                onClicked: root.shoot()
                contentItem: MaterialSymbol {
                    horizontalAlignment: Text.AlignHCenter
                    text: root.recording ? "stop" : root.video ? "fiber_manual_record" : "photo_camera"
                    fill: 1
                    iconSize: 30
                    color: Appearance.colors.colOnPrimary
                }
                FocusRing { anchors.margins: -5; radius: 37 } // Apart: it has the same color
                StyledToolTip {
                    id: tip
                    text: root.recording ? Translation.tr("Stop") : root.video ? Translation.tr("Record") : Translation.tr("Take a photo")
                }
            }
            RippleButton {
                id: lastTake
                anchors { right: parent.right; rightMargin: 20; verticalCenter: parent.verticalCenter }
                visible: root.last !== null
                implicitWidth: 56
                implicitHeight: 56
                buttonRadius: Appearance.rounding.small
                activeFocusOnTab: true
                Accessible.name: lastTip.text
                onClicked: Qt.openUrlExternally(root.last.uri)
                contentItem: Item {
                    Image {
                        anchors.fill: parent
                        visible: !root.video
                        source: root.video ? "" : root.last?.uri ?? ""
                        sourceSize: Qt.size(112, 112)
                        asynchronous: true
                        fillMode: Image.PreserveAspectCrop
                    }
                    MaterialSymbol {
                        anchors.centerIn: parent
                        visible: root.video
                        text: "play_circle"
                        iconSize: 28
                        color: Appearance.colors.colOnSurface
                    }
                }
                FocusRing { radius: Appearance.rounding.small + 2 }
                StyledToolTip {
                    id: lastTip
                    text: Translation.tr("Open the last one")
                }
            }
        }
    }
}
