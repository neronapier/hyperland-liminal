import QtQuick
import Quickshell.Io

/**
 * Takes the place of the agent of the system, which needs a session and its administrators. Here there are two, and the
 * password of each one is «buena» with their name.
 */
QtObject {
    id: agent
    property bool isActive: false
    property var flow: null
    property string result: ""
    signal authenticationRequestStarted

    function end(result) {
        agent.result = result;
        agent.isActive = false;
        agent.flow = null;
    }

    readonly property QtObject request: QtObject {
        id: request
        readonly property string actionId: "org.freedesktop.policykit.exec"
        readonly property string message: "Authentication is needed to run `/usr/bin/true' as the super user"
        readonly property string iconName: ""
        readonly property string inputPrompt: "Password: "
        readonly property bool responseVisible: false
        readonly property list<QtObject> identities: [
            QtObject {
                readonly property string string: "gonzales"
                readonly property string displayName: "Gonzales Alberto"
            },
            QtObject {
                readonly property string string: "perez"
                readonly property string displayName: "Pérez Juan"
            }
        ]
        property QtObject selectedIdentity: identities[0]
        signal authenticationFailed

        // The real one also starts again
        onSelectedIdentityChanged: request.authenticationFailed()

        function submit(text) {
            agent.checking.text = text;
            agent.checking.start();
        }
        function cancelAuthenticationRequest() {
            agent.end("cancelada");
        }
    }
    readonly property Timer checking: Timer {
        property string text
        interval: 4000 // Long enough to look at what can be done meanwhile
        onTriggered: {
            if (text === `buena ${request.selectedIdentity.string}`)
                agent.end("concedida");
            else
                request.authenticationFailed();
        }
    }
    readonly property IpcHandler driver: IpcHandler {
        target: "permiso"
        function ask(): void {
            agent.result = "";
            request.selectedIdentity = request.identities[0];
            agent.flow = request;
            agent.isActive = true;
            agent.authenticationRequestStarted();
        }
        function result(): string {
            return agent.result;
        }
    }
}
