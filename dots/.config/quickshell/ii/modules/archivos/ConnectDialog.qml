pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * Connects to a server, asking for what is missing: the address, who one is, which of its folders, or whether that
 * server is the one it says it is.
 */
FilesDialog {
    id: root
    // One that is known: its address (`id` if it is in the list) and what it has answered
    property string server: ""
    property string address: ""
    property string name: ""
    property string kind: "smb"
    property var need: ({ need: "address" })

    property string user: ""
    property string share: ""
    property bool working: false
    property string error: ""
    readonly property string step: need.need
    readonly property bool asksWho: step === "password"
    signal connected(string uri)

    wide: step === "identity" || step === "changed" ? 570 : 460

    title: {
        switch (step) {
        case "address": return Translation.tr("Connect to a server");
        case "share": return Translation.tr("Folders of “%1”").arg(root.shownName);
        case "identity": return Translation.tr("Is this your server?");
        case "changed": return Translation.tr("This is not the same server as before");
        default: return Translation.tr("Sign in to “%1”").arg(root.shownName);
        }
    }
    readonly property string shownName: name || addressField.text.replace(/^\w+:\/\//, "").replace(/^[^@\/]*@/, "")
    text: {
        switch (step) {
        case "share": return Translation.tr("Choose which one to open.");
        case "identity": return Translation.tr("It is the first time you connect to “%1”. Compare its fingerprint with the one its administrator gives you: if it is another one, someone could be reading what you send.").arg(need.host);
        case "changed": return Translation.tr("“%1” has shown a different identity from the one it had, and nothing has been sent to it. It may have been reinstalled, or someone may be pretending to be it.").arg(need.host);
        }
        return "";
    }

    function attempt(more) {
        if (root.working) return;
        if (root.step === "address" && addressField.text.trim() === "") {
            addressField.forceActiveFocus();
            return;
        }
        root.error = "";
        root.working = true;
        const who = root.server !== "" ? { server: root.server } : { address: root.address || addressField.text.trim(), kind: root.kind };
        const request = Object.assign({ do: "connect", user: userField.text.trim(), password: passwordField.text, save: keep.checked, share: root.share }, who, more ?? {});
        FilesEngine.ask(request, r => {
            // It may have been closed while waiting
            if (!root || !root.opened) return;
            root.working = false;
            root.receive(r);
        });
    }

    function receive(r) {
        if (r.uri) {
            root.connected(r.start || r.uri);
            root.close();
        } else if (r.need) {
            if (r.wrong) {
                root.error = Translation.tr("The user or the password is not correct");
                passwordField.text = "";
            }
            const before = root.step;
            root.need = r;
            // It is another question in the same window: the screen reader does not notice by itself
            if (root.step !== before) Qt.callLater(() => no.Accessible.announce([root.title, root.text].filter(t => t.length > 0).join("\n"), Accessible.Assertive));
        } else {
            root.error = r.error ? r.error.charAt(0).toUpperCase() + r.error.slice(1) + "." : "";
        }
        Qt.callLater(root.settle);
    }

    /** The keyboard goes to what has to be filled in. */
    function settle() {
        if (root.step === "address") addressField.forceActiveFocus();
        else if (root.asksWho) (userField.text === "" ? userField : passwordField).forceActiveFocus();
        else if (root.step === "share") shares.itemAtIndex(0)?.forceActiveFocus(Qt.TabFocusReason);
        else no.forceActiveFocus();
    }

    Component.onCompleted: userField.text = root.user
    onOpened: settle()

    component Label: StyledText {
        Layout.fillWidth: true
        Layout.bottomMargin: -6
        font.pixelSize: Appearance.font.pixelSize.smallie
        color: Appearance.colors.colOnSurfaceVariant
    }

    Row {
        visible: root.step === "address"
        spacing: 2
        SelectionGroupButton {
            leftmost: true
            buttonIcon: "folder_shared"
            buttonText: Translation.tr("Windows or NAS")
            toggled: root.kind === "smb"
            onClicked: root.kind = "smb"
        }
        SelectionGroupButton {
            rightmost: true
            buttonIcon: "terminal"
            buttonText: "SFTP (SSH)"
            toggled: root.kind === "sftp"
            onClicked: root.kind = "sftp"
        }
    }
    Label {
        visible: root.step === "address"
        text: Translation.tr("Address")
    }
    FilesField {
        id: addressField
        visible: root.step === "address"
        enabled: !root.working
        Layout.fillWidth: true
        Accessible.name: Translation.tr("Address")
        placeholderText: root.kind === "smb" ? Translation.tr("nas.local or 192.168.1.20/Photos") : Translation.tr("server.example.com or 192.168.1.20:2222")
        inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhNoAutoUppercase
        onTextEdited: {
            root.error = "";
            const kind = text.match(/^(smb|sftp|ssh):\/\//i)?.[1].toLowerCase();
            if (kind) root.kind = kind === "smb" ? "smb" : "sftp";
        }
        onAccepted: root.attempt()
    }

    Label {
        visible: userField.visible
        text: Translation.tr("User")
    }
    FilesField {
        id: userField
        visible: root.step === "address" || root.asksWho
        enabled: !root.working
        Layout.fillWidth: true
        Accessible.name: Translation.tr("User")
        placeholderText: root.step === "address" && root.kind === "smb" ? Translation.tr("Empty if it doesn't need one") : ""
        inputMethodHints: Qt.ImhNoPredictiveText | Qt.ImhNoAutoUppercase
        onTextEdited: root.error = ""
        onAccepted: root.step === "address" ? root.attempt() : passwordField.forceActiveFocus()
    }
    Label {
        visible: passwordField.visible
        text: Translation.tr("Password")
    }
    FilesField {
        id: passwordField
        visible: root.step === "address" || root.asksWho
        enabled: !root.working
        Layout.fillWidth: true
        Accessible.name: Translation.tr("Password")
        Accessible.description: reveal.toggled ? "" : Translation.tr("Password") // Qt gives no name to those of passwords
        leftPadding: Translation.rightToLeft ? 44 : 12
        rightPadding: Translation.rightToLeft ? 12 : 44
        echoMode: reveal.toggled ? TextInput.Normal : TextInput.Password
        invalid: root.asksWho && root.error !== ""
        onTextEdited: root.error = ""
        onAccepted: root.attempt()
        FilesButton {
            id: reveal
            anchors.right: parent.right
            anchors.rightMargin: 4
            anchors.verticalCenter: parent.verticalCenter
            implicitWidth: 30
            implicitHeight: 30
            iconSize: 18
            symbol: toggled ? "visibility_off" : "visibility"
            tip: toggled ? Translation.tr("Hide the password") : Translation.tr("Show the password")
            colBackgroundToggled: "transparent"
            onClicked: toggled = !toggled
        }
    }
    FilesCheck {
        id: keep
        visible: passwordField.visible
        enabled: !root.working && passwordField.text !== ""
        opacity: enabled ? 1 : 0.5
        Layout.fillWidth: true
        text: Translation.tr("Keep the password in the keyring")
    }

    StyledListView {
        id: shares
        visible: root.step === "share"
        Layout.fillWidth: true
        Layout.fillHeight: true
        implicitHeight: Math.min(contentHeight, 320)
        clip: true
        spacing: 2
        model: root.need.shares ?? []
        delegate: RippleButton {
            id: one
            required property var modelData
            required property int index
            width: ListView.view.width
            implicitHeight: 48
            padding: 0
            enabled: !root.working
            buttonRadius: Appearance.rounding.small
            pointingHandCursor: false
            focusPolicy: Qt.StrongFocus
            focusGap: 0
            Accessible.name: modelData.name
            Accessible.description: modelData.about ?? ""
            Keys.onDownPressed: shares.itemAtIndex(index + 1)?.forceActiveFocus(Qt.TabFocusReason)
            Keys.onUpPressed: shares.itemAtIndex(index - 1)?.forceActiveFocus(Qt.TabFocusReason)
            Keys.onReturnPressed: clicked()
            Keys.onEnterPressed: clicked()
            onActiveFocusChanged: if (activeFocus) shares.positionViewAtIndex(index, ListView.Contain)
            onClicked: {
                root.share = modelData.name;
                root.attempt();
            }
            contentItem: RowLayout {
                spacing: 12
                FileIcon {
                    Layout.leftMargin: 12
                    size: 28
                    kind: "folder"
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    Layout.rightMargin: 12
                    spacing: 0
                    StyledText {
                        Layout.fillWidth: true
                        text: one.modelData.name
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        font.family: Appearance.font.family.main
                        color: Appearance.colors.colOnSurface
                    }
                    StyledText {
                        visible: text !== ""
                        Layout.fillWidth: true
                        text: one.modelData.about ?? ""
                        textFormat: Text.PlainText
                        elide: Text.ElideRight
                        font.family: Appearance.font.family.main
                        font.pixelSize: Appearance.font.pixelSize.smaller
                        color: Appearance.colors.colOnSurfaceVariant
                    }
                }
            }
        }
    }

    Rectangle {
        visible: root.step === "identity" || root.step === "changed"
        Layout.fillWidth: true
        implicitHeight: printColumn.implicitHeight + 24
        radius: Appearance.rounding.small
        color: Appearance.m3colors.m3surfaceContainerHighest
        border.width: serverPrint.activeFocus ? 2 : 0
        border.color: Appearance.colors.colPrimary
        ColumnLayout {
            id: printColumn
            anchors {
                left: parent.left
                right: parent.right
                verticalCenter: parent.verticalCenter
                margins: 14
            }
            spacing: 4
            StyledText {
                id: printTitle
                Layout.fillWidth: true
                font.pixelSize: Appearance.font.pixelSize.smallie
                color: Appearance.colors.colOnSurfaceVariant
                text: root.step === "changed" ? Translation.tr("Fingerprint it shows now") : Translation.tr("Fingerprint (%1)").arg(root.need.type ?? "")
            }
            TextEdit { // To be able to copy it
                id: serverPrint
                Layout.fillWidth: true
                readOnly: true
                selectByMouse: true
                activeFocusOnTab: true
                Accessible.name: printTitle.text
                wrapMode: TextEdit.WrapAnywhere
                text: root.need.fingerprint ?? ""
                color: Appearance.colors.colOnSurface
                selectionColor: Appearance.colors.colPrimary
                selectedTextColor: Appearance.colors.colOnPrimary
                renderType: Text.NativeRendering
                font.family: Appearance.font.family.monospace
                font.pixelSize: Appearance.font.pixelSize.small
            }
        }
    }
    StyledText {
        visible: root.step === "changed"
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        textFormat: Text.PlainText
        color: Appearance.colors.colOnSurfaceVariant
        text: root.server !== "" ? Translation.tr("If you know that it was reinstalled, remove it from the list and connect again.")
            : Translation.tr("If you know that it was reinstalled, delete its line from ~/.ssh/known_hosts and connect again.")
    }

    StyledText {
        visible: root.error !== ""
        onTextChanged: if (text !== "") Accessible.announce(text, Accessible.Assertive)
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        textFormat: Text.PlainText
        text: root.error
        color: Appearance.colors.colError
        Accessible.role: Accessible.AlertMessage
    }

    buttons: [
        FilesDialogButton {
            main: true
            visible: root.step !== "changed" && root.step !== "share"
            enabled: !root.working && (root.step !== "address" || addressField.text.trim() !== "")
            buttonText: root.working ? Translation.tr("Connecting…") : root.step === "identity" ? Translation.tr("It is my server, connect") : Translation.tr("Connect")
            onClicked: root.attempt(root.step === "identity" ? { trust: root.need.fingerprint } : {})
        },
        FilesDialogButton {
            id: no
            buttonText: root.step === "changed" ? Translation.tr("Close") : Translation.tr("Cancel")
            onClicked: root.close()
        }
    ]
}
