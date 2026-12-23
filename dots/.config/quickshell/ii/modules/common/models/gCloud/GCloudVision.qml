pragma ComponentBehavior: Bound
import QtQuick
import Quickshell.Io
import qs.modules.common.functions
import qs.services
import qs.modules.common
import ".."

GCloudApi {
    id: root

    property string imagePath: ""
    readonly property bool preparationReady: GoogleCloud.tokenReady && imagePath !== ""

    function annotateImage(imageUri: string) {
        resetState();
        root.state = GCloudApi.State.Preparing;
        root.imagePath = "";
        GoogleCloud.load();
        root.imagePath = FileUtils.trimFileProtocol(imageUri);
    }

    onPreparationReadyChanged: {
        if (!preparationReady) return;
        if (GoogleCloud.tokenError || GoogleCloud.keyError) {
            root.state = GCloudApi.State.Error;
            root.error(Translation.tr("Set your Google Cloud service account key"));
            return;
        }
        root.state = GCloudApi.State.Processing;
        lookProc.running = true;
    }

    Process {
        id: lookProc
        command: ["liminal", "gcloud", "vision", "--", GoogleCloud.projectId, root.imagePath]
        // By environment: arguments are visible to every user in /proc
        environment: ({ GCLOUD_TOKEN: GoogleCloud.token })
        stdout: StdioCollector {
            onStreamFinished: root.handleApiOutput(text)
        }
    }
}
