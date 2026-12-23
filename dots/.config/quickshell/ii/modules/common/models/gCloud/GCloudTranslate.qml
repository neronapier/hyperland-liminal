pragma ComponentBehavior: Bound
import QtQuick
import Quickshell.Io
import qs.services
import ".."

GCloudApi {
    id: root

    property list<string> pendingStrings
    property bool setupReady: false
    readonly property bool preparationReady: GoogleCloud.tokenReady && setupReady

    function translateStrings(strings: list<string>) {
        GoogleCloud.load();
        root.setupReady = false;
        root.pendingStrings = strings;
        root.state = GCloudApi.State.Preparing;
        root.setupReady = true;
    }

    onPreparationReadyChanged: {
        if (!preparationReady) return;
        root.state = GCloudApi.State.Processing;

        const targetLang = Translation.languageCode;
        const payload = {
            "targetLanguageCode": targetLang,
            "contents": root.pendingStrings,
            "mimeType": "text/plain"
        };

        translateProc.payload = JSON.stringify(payload);
        translateProc.stdinEnabled = true;
        translateProc.running = true;
    }

    Process {
        id: translateProc
        property string payload
        command: ["liminal", "gcloud", "translate", "--", GoogleCloud.projectId]
        // By environment: arguments are visible to every user in /proc
        environment: ({ GCLOUD_TOKEN: GoogleCloud.token })
        onStarted: {
            write(payload);
            stdinEnabled = false;
        }
        stdout: StdioCollector {
            onStreamFinished: root.handleApiOutput(text)
        }
    }
}
