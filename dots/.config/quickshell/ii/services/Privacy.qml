pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Io
import Quickshell.Services.Pipewire

/**
 * Which programs are using the microphone, the camera or the screen, and our own recording.
 */
Singleton {
    id: root

    /** One for each program: { name, uses }, where `uses` has "microphone", "camera" or "screen", in that order. */
    readonly property var programs: {
        const found = new Map();
        const add = (id, use) => {
            const name = id === "org.quickshell" ? "Umbra" : AppSearch.appName(id) || Translation.tr("Unknown Application");
            found.set(name, [...(found.get(name) ?? []), use]);
        };
        root.links.forEach(link => {
            // What our recording takes is already in its own notice
            if (root.recording && link.target.name.startsWith("wf-recorder"))
                return;
            add(root.programOf(link.target), root.useOf(link));
        });
        root.watched.cameras.forEach(id => add(id, "camera"));
        return Array.from(found, ([name, uses]) => ({
                    "name": name,
                    "uses": ["microphone", "camera", "screen"].filter(use => uses.includes(use))
                }));
    }
    readonly property var uses: ["microphone", "camera", "screen"].filter(use => root.programs.some(p => p.uses.includes(use)))
    readonly property var names: ({
            "microphone": Translation.tr("the microphone"),
            "camera": Translation.tr("the camera"),
            "screen": Translation.tr("the shared screen")
        })
    /** One line for each program, for whoever cannot see the icons. */
    readonly property string description: root.programs.map(p => Translation.tr("%1 is using %2").arg(p.name).arg(root.inWords(p.uses))).join("\n")

    function inWords(uses): string {
        const words = uses.map(use => root.names[use]);
        const last = words.pop();
        return words.length > 0 ? Translation.tr("%1 and %2").arg(words.join(", ")).arg(last) : last;
    }

    /** { since, sound, mic } while we are recording the screen; null if not. */
    readonly property var recording: root.watched.recording
    property int seconds: 0
    readonly property string time: {
        const two = n => String(n).padStart(2, "0");
        const [hours, minutes] = [Math.floor(root.seconds / 3600), Math.floor(root.seconds / 60) % 60];
        return hours > 0 ? `${hours}:${two(minutes)}:${two(root.seconds % 60)}` : `${minutes}:${two(root.seconds % 60)}`;
    }
    readonly property string recordingDescription: !root.recording ? "" : //
    root.recording.mic ? (root.recording.sound ? Translation.tr("Recording the screen, the sound and the microphone") : Translation.tr("Recording the screen and the microphone")) : //
    root.recording.sound ? Translation.tr("Recording the screen and the sound") : Translation.tr("Recording the screen")

    function stopRecording() {
        // Never the plain order: if it had just ended by itself, another one would start.
        Quickshell.execDetached(["liminal", "record", "--stop"]);
    }

    // Listening to what comes out of the speakers or of another program is not using the microphone.
    readonly property var links: Pipewire.linkGroups.values.filter(link => {
        const type = link.source?.type;
        return type === PwNodeType.VideoSource || (type === PwNodeType.AudioSource && link.target?.type === PwNodeType.AudioInStream);
    })

    function useOf(link): string {
        if (link.source.type === PwNodeType.AudioSource)
            return "microphone";
        // For PipeWire both are pictures: the cameras come from these two, or say it themselves.
        return /^(v4l2|libcamera)_/.test(link.source.name) || link.source.properties["media.role"] === "Camera" ? "camera" : "screen";
    }
    function programOf(node): string {
        // Our own level of the microphone, in the settings
        if (node.name === "quickshell")
            return "org.quickshell";
        const program = node.properties["application.process.binary"] ?? "";
        // Many browsers say the name of their sound library, but a language says nothing.
        return (/^(python|node|electron|java)[\d.]*$/.test(program) ? "" : program) || node.properties["application.name"] || node.name;
    }

    PwObjectTracker {
        objects: root.links.map(link => link.source).concat(root.links.map(link => link.target))
    }

    // What does not go through PipeWire
    property var watched: ({
            "cameras": [],
            "recording": null
        })
    onRecordingChanged: root.count()
    function count() {
        root.seconds = root.recording ? Math.max(0, Math.floor(Date.now() / 1000 - root.recording.since)) : 0;
    }
    Timer {
        running: root.recording !== null
        interval: 1000
        repeat: true
        onTriggered: root.count()
    }
    Process {
        id: watcher
        running: true
        command: ["liminal", "privacy", "watch"]
        stdout: SplitParser {
            onRead: data => root.watched = JSON.parse(data)
        }
        onExited: {
            root.watched = {
                "cameras": [],
                "recording": null
            };
            again.start();
        }
    }
    Timer {
        id: again
        interval: 30000
        onTriggered: watcher.running = true
    }
}
