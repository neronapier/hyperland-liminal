import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** The Internet of this computer for phones and others. Only with a card that can do it. */
SettingGroup {
    id: root
    /** What `system network` says of it, and of the rest. */
    property var info: null
    property bool online: true
    signal changed()

    section: "hotspot"
    visible: root.info !== null
    title: Translation.tr("Share the internet")

    readonly property bool on: root.info?.on ?? false
    readonly property bool ready: root.info?.ready ?? false
    readonly property bool taken: (root.info?.taken ?? false) && !root.on

    SystemCommand {
        id: change
        onDone: root.changed()
        onFailed: root.changed()
    }
    PackageJob {
        id: job
        onExited: root.changed()
    }

    SettingSwitch {
        icon: "wifi_tethering"
        title: Translation.tr("Share over Wi-Fi")
        subtitle: !root.ready ? Translation.tr("Other devices would connect to this computer. A small program has to be installed.")
            : root.taken ? Translation.tr("The internet comes in through the only Wi-Fi card. To share it, plug in a network cable.")
            : root.on ? (root.online ? Translation.tr("Other devices can connect to “%1”").arg(root.info.ssid) : Translation.tr("“%1” is on, but this computer has no internet to share").arg(root.info.ssid))
            : Translation.tr("Creates a Wi-Fi network so that phones and other computers use the internet of this one")
        enabled: root.ready && !root.taken
        checked: root.on
        busy: change.busy
        onChanged: on => {
            if (!on) change.ask(["liminal", "system", "network", "hotspot", "off"]);
            // The first time, the name and the password are chosen.
            else if (!root.info.uuid) dialog.show();
            else change.ask(["liminal", "system", "network", "hotspot"], null, d => change.ask(["liminal", "system", "network", "hotspot", "on", "--", d.ssid], d.password));
        }
    }
    SettingRow {
        visible: !root.ready
        icon: "download"
        title: Translation.tr("Program to share the internet")
        SettingButton {
            enabled: !job.busy
            buttonText: Translation.tr("Install")
            onClicked: job.install(["dnsmasq"], false)
        }
    }
    PackageProgress { job: job }
    SettingRow {
        visible: root.ready && !!root.info?.uuid
        icon: "qr_code_2"
        title: root.on ? Translation.tr("Connect a device") : Translation.tr("Name and password")
        subtitle: root.on ? Translation.tr("QR code, name and password") : root.info?.ssid ?? ""
        clickable: true
        onClicked: dialog.show()
    }
    SettingNotice {
        Layout.margins: 8
        error: true
        text: change.error
        SettingButton {
            symbol: "close"
            tip: Translation.tr("Close")
            onClicked: change.error = ""
        }
    }

    SettingDialog {
        id: dialog
        property var saved: null
        property var code: null
        readonly property bool edited: ssid.text !== dialog.saved?.ssid || secret.text !== dialog.saved?.password
        readonly property bool plain: /^[ -~]*$/.test(secret.text)

        function show() {
            dialog.saved = dialog.code = null;
            dialog.error = ssid.text = secret.text = "";
            secret.revealed = true;
            dialog.open();
            reading.ask(["liminal", "system", "network", "hotspot"], null, d => {
                dialog.saved = d;
                ssid.text = d.ssid;
                secret.text = d.password;
                if (root.on) reading.ask(["liminal", "system", "network", "qr", root.info.uuid], null, code => dialog.code = code);
                else ssid.focusInput();
            });
        }

        title: root.on ? Translation.tr("Connect a device") : Translation.tr("Share over Wi-Fi")
        description: root.on ? Translation.tr("Point the camera of the phone at the code, or look for the network and write its password") : Translation.tr("The other devices will see this name and will need the password")
        acceptText: root.on ? Translation.tr("Save") : Translation.tr("Share")
        cancelText: root.on && !dialog.edited ? Translation.tr("Close") : Translation.tr("Cancel")
        showAccept: !root.on || dialog.edited
        busy: starting.busy
        acceptEnabled: dialog.saved !== null && ssid.text.trim().length > 0 && secret.text.length >= 8 && dialog.plain
        onAccepted: {
            dialog.error = "";
            starting.ask(["liminal", "system", "network", "hotspot", "on", "--", ssid.text.trim()], secret.text);
        }

        SystemCommand {
            id: reading
            onFailed: error => dialog.error = error
        }
        SystemCommand {
            id: starting
            onDone: {
                dialog.close();
                root.changed();
            }
            onFailed: error => {
                dialog.error = error;
                root.changed();
            }
        }
        QrCode {
            visible: root.on && dialog.code !== null && !dialog.edited
            Layout.alignment: Qt.AlignHCenter
            rows: dialog.code?.rows ?? []
            Accessible.role: Accessible.Graphic
            Accessible.name: Translation.tr("QR code, name and password")
        }
        SettingField {
            id: ssid
            label: Translation.tr("Name of the network")
            input.maximumLength: 32
            onAccepted: secret.focusInput()
        }
        SettingField {
            id: secret
            secret: true
            label: Translation.tr("Password")
            hint: Translation.tr("At least 8 characters")
            problem: dialog.plain ? "" : Translation.tr("Without accents, ñ or emojis: some devices could not write it")
            input.maximumLength: 63
            onAccepted: dialog.submit()
        }
    }
}
