pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Services.Pipewire
import qs.modules.common
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Sound")
    PwObjectTracker {
        objects: [...Audio.outputDevices, ...Audio.inputDevices, ...Audio.outputAppNodes, ...Audio.inputAppNodes]
    }

    component Device: SettingRadio {
        id: device
        required property var modelData
        property bool input: false
        active: (device.input ? Audio.source : Audio.sink) === device.modelData
        title: device.modelData.description || device.modelData.nickname || device.modelData.name
        onChosen: device.input ? Audio.setDefaultSource(device.modelData) : Audio.setDefaultSink(device.modelData)
    }
    component Volume: SettingSlider {
        id: volume
        property var node
        property string onIcon: "volume_up"
        property string offIcon: "volume_off"
        icon: volume.node?.audio?.muted ? volume.offIcon : volume.onIcon
        title: Translation.tr("Volume")
        enabled: !!volume.node?.audio
        value: Math.min(1, volume.node?.audio?.volume ?? 0)
        onMoved: v => {
            if (volume.node?.audio) volume.node.audio.volume = v;
        }
        SettingButton {
            symbol: volume.node?.audio?.muted ? volume.offIcon : volume.onIcon
            tip: volume.node?.audio?.muted ? Translation.tr("Unmute") : Translation.tr("Mute")
            onClicked: volume.node.audio.muted = !volume.node.audio.muted
        }
    }

    SettingGroup {
        section: "output"
        title: Translation.tr("Output")
        StyledText {
            visible: Audio.outputDevices.length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("There are no speakers or headphones")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel { values: Audio.outputDevices }
            Device {}
        }
        Volume {
            visible: Audio.outputDevices.length > 0
            node: Audio.sink
        }
        SettingRow {
            visible: Audio.outputDevices.length > 0
            icon: "graphic_eq"
            title: Translation.tr("Test the speakers")
            Repeater {
                model: [
                    { side: "left", name: Translation.tr("Left") },
                    { side: "right", name: Translation.tr("Right") }
                ]
                SettingButton {
                    required property var modelData
                    buttonText: modelData.name
                    onClicked: Quickshell.execDetached(["pw-play", `/usr/share/sounds/freedesktop/stereo/audio-channel-front-${modelData.side}.oga`])
                }
            }
        }
    }

    SettingGroup {
        section: "input"
        title: Translation.tr("Input")
        StyledText {
            visible: Audio.inputDevices.length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("There is no microphone")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel { values: Audio.inputDevices }
            Device { input: true }
        }
        Volume {
            visible: Audio.inputDevices.length > 0
            node: Audio.source
            onIcon: "mic"
            offIcon: "mic_off"
        }
        SettingRow {
            visible: Audio.inputDevices.length > 0
            icon: "mic"
            title: Translation.tr("Test the microphone")
            subtitle: Translation.tr("Speak: the bar has to move")
            PwNodePeakMonitor {
                id: peak
                node: Audio.source
                enabled: root.visible && !!Audio.source
            }
            StyledProgressBar {
                valueBarWidth: 230
                valueBarHeight: 6
                value: Math.min(1, Math.sqrt(peak.peak ?? 0))
            }
        }
    }

    SettingGroup {
        section: "apps"
        title: Translation.tr("Volume of each application")
        StyledText {
            visible: Audio.outputAppNodes.length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("Applications appear here while they play something")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel { values: Audio.outputAppNodes }
            Volume {
                required property var modelData
                node: modelData
                title: Audio.appNodeDisplayName(modelData)
                subtitle: modelData.properties["media.name"] ?? ""
            }
        }
    }
}
