import QtQuick
import qs.services

/**
 * Opens and takes out disks, phones and servers, asking for what is missing. For the window of Archivos and the dialog to
 * choose files: `window` has `tabs`, `tab`, `capital()` and `askEngine()`.
 */
Item {
    id: root
    required property var window
    required property FilesToast notices
    required property FilesSidebar places

    Component { id: askComponent; AskDialog {} }
    Component { id: connectComponent; ConnectDialog {} }

    function connectDialog(props, answer) {
        const d = connectComponent.createObject(root, props);
        d.connected.connect(uri => root.window.tab.go(uri, null));
        if (answer) d.need = answer;
        d.open();
    }

    /** `then` instead of going to its folder. */
    function openServer(server, then) {
        const request = server.found ? { do: "connect", address: server.id, kind: server.kind } : { do: "connect", server: server.id };
        const t = root.window.tab;
        FilesEngine.connectTo(server.id, request, r => {
            if (r.uri) then ? then() : root.window.tabs.includes(t) && t.go(r.start || r.uri, null);
            else if (r.need) root.connectDialog({ server: server.found ? "" : server.id, address: server.id, name: server.name, kind: server.kind, user: server.user ?? "" }, r);
            else root.notices.show(root.window.capital(r.error ?? "") + ".", true);
        });
    }

    function openPhone(phone, then) {
        const t = root.window.tab;
        FilesEngine.connectTo(phone.id, { do: "phone", phone: phone.id }, r => {
            if (r.uri) {
                then ? then() : root.window.tabs.includes(t) && t.go(r.uri, null);
                return;
            }
            if (!r.locked) {
                root.notices.show(root.window.capital(r.error ?? "") + ".", true);
                return;
            }
            const d = askComponent.createObject(root, {
                title: Translation.tr("“%1” is locked").arg(phone.name), action: Translation.tr("Try again"),
                text: Translation.tr("Unlock its screen. If it asks what to use USB for, choose “File transfer”.")
            });
            d.accepted.connect(() => root.openPhone(phone, then));
            d.open();
        });
    }

    function leaveFar(place, force) {
        root.window.tabs.filter(t => t.uri === place.uri || t.uri.startsWith(place.uri + "/")).forEach(t => t.go(FilesEngine.home, null));
        FilesEngine.ask(Object.assign({ do: "disconnect", force: force }, place.phone ? { phone: place.id } : { server: place.id }), r => {
            if (r.busy) {
                const d = askComponent.createObject(root, {
                    title: Translation.tr("“%1” is in use").arg(place.name), action: Translation.tr("Disconnect anyway"), danger: true,
                    text: r.busy.length > 0 ? Translation.tr("%1 has files of it open. What is not saved would be lost.").arg(r.busy.join(", ")) : Translation.tr("Some program has files of it open. What is not saved would be lost.")
                });
                d.accepted.connect(() => root.leaveFar(place, true));
                d.open();
            } else if (r.error) {
                root.notices.show(root.window.capital(r.error) + ".", true);
            } else {
                root.notices.show(place.phone ? Translation.tr("You can now unplug “%1”").arg(place.name) : Translation.tr("“%1” disconnected").arg(place.name), false);
            }
        });
    }

    function forgetServer(server) {
        const d = askComponent.createObject(root, {
            title: Translation.tr("Remove “%1” from the list?").arg(server.name), action: Translation.tr("Remove"),
            text: Translation.tr("Its password is also removed from the keyring. The files on the server are not touched.")
        });
        d.accepted.connect(() => {
            root.window.tabs.filter(t => server.uri && (t.uri === server.uri || t.uri.startsWith(server.uri + "/"))).forEach(t => t.go(FilesEngine.home, null));
            root.window.askEngine({ do: "forget-server", server: server.id });
        });
        d.open();
    }

    /** What the tab was looking at is no longer connected. */
    function reconnect(t) {
        const was = p => !p.uri && FilesEngine.lastPlaces[p.id] && (t.uri + "/").startsWith(FilesEngine.lastPlaces[p.id] + "/");
        const server = FilesEngine.servers.find(was), phone = FilesEngine.phones.find(was);
        if (server) root.openServer(server, () => t.load());
        else if (phone) root.openPhone(phone, () => t.load());
        else t.load();
    }

    function driveAction(what, drive, password) {
        if (drive.connect) {
            root.connectDialog({});
            return;
        }
        if (drive.server || drive.phone) {
            if (what === "leave") root.leaveFar(drive, false);
            else if (drive.phone) root.openPhone(drive);
            else root.openServer(drive);
            return;
        }
        const request = { do: "drives", what: what === "open" ? (drive.locked ? "unlock" : "mount") : what, drive: drive.id, password: password ?? "" };
        if (drive.locked && what === "open" && !password) {
            const d = askComponent.createObject(root, {
                title: Translation.tr("Unlock the disk"), text: Translation.tr("Write its password to see what it has."), action: Translation.tr("Unlock"), password: true
            });
            d.accepted.connect(text => root.driveAction(what, drive, text));
            d.open();
            return;
        }
        // Nobody can stay inside while it is taken out
        if (what !== "open") root.window.tabs.filter(t => t.uri === drive.uri || t.uri.startsWith(drive.uri + "/")).forEach(t => t.go(FilesEngine.home, null));
        if (what === "eject") root.notices.show(Translation.tr("Finishing writing to “%1”…").arg(root.places.driveName(drive)), false);
        FilesEngine.ask(request, r => {
            if (r.error !== undefined) {
                root.notices.shown = false;
                if (r.error !== "") root.notices.show(root.window.capital(r.error) + ".", true);
            } else if (what === "open") {
                root.window.tab.go(r.uri, null);
            } else {
                root.notices.show(what === "eject" ? Translation.tr("You can now unplug “%1”").arg(root.places.driveName(drive)) : Translation.tr("“%1” unmounted").arg(root.places.driveName(drive)), false);
            }
        });
    }
}
