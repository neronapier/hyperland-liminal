pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Dialogs
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.archivos
import qs.services

/** Copies of the personal folders on another disk: starting, how they are going, and getting files back. */
SettingPage {
    id: root
    title: Translation.tr("Backups")
    loading: !status.loaded && status.error === ""
    errorSource: change

    readonly property var info: status.result ?? { installed: true, set: false, folders: {} }
    readonly property bool set: root.info.set ?? false
    readonly property var running: root.info.running ?? null
    readonly property var last: root.info.last ?? null
    readonly property var folders: [
        { id: "documents", icon: "description", name: Translation.tr("Documents") },
        { id: "pictures", icon: "image", name: Translation.tr("Pictures") },
        { id: "desktop", icon: "desktop_windows", name: Translation.tr("Desktop") },
        { id: "music", icon: "music_note", name: Translation.tr("Music") },
        { id: "videos", icon: "movie", name: Translation.tr("Videos") },
        { id: "downloads", icon: "download", name: Translation.tr("Downloads") }
    ].filter(f => root.info.folders?.[f.id]).map(f => Object.assign(f, { paths: [root.info.folders[f.id]] })).concat([
        { id: "settings", icon: "tune", name: Translation.tr("Settings of the programs"), paths: root.info.settings ?? [] }
    ])
    readonly property var frequencies: [
        { name: Translation.tr("Every hour"), value: "hour" }, { name: Translation.tr("Every day"), value: "day" },
        { name: Translation.tr("Every week"), value: "week" }, { name: Translation.tr("Only when I ask"), value: "manual" }
    ]

    SystemCommand { id: status }
    SystemCommand {
        id: change
        onDone: root.refresh()
        onFailed: root.refresh()
    }
    function refresh() {
        if (!status.busy) status.ask(["liminal", "system", "backup"]);
    }
    Component.onCompleted: root.refresh()
    Timer {
        interval: root.running ? 700 : 3000
        repeat: true
        running: root.visible && root.info.installed
        onTriggered: root.refresh()
    }

    function capital(text: string): string {
        return text.charAt(0).toUpperCase() + text.slice(1);
    }
    function size(bytes: real): string {
        const units = ["B", "KB", "MB", "GB", "TB"];
        let i = 0;
        while (bytes >= 1000 && i < 4) {
            bytes /= 1000;
            i++;
        }
        return `${bytes.toLocaleString(Qt.locale(), "f", i < 3 || bytes >= 100 ? 0 : 1)} ${units[i]}`;
    }
    function moment(when: date): string {
        const today = new Date();
        const day = d => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
        const ago = Math.round((day(today) - day(when)) / 86400000);
        const hour = Qt.locale().toString(when, Config.options?.time.format ?? "hh:mm");
        if (ago === 0) return Translation.tr("today at %1").arg(hour);
        if (ago === 1) return Translation.tr("yesterday at %1").arg(hour);
        return Translation.tr("%1 at %2").arg(Qt.locale().toString(when, when.getFullYear() === today.getFullYear() ? Translation.tr("MMMM d") : Translation.tr("MMMM d, yyyy"))).arg(hour);
    }
    function short(path: string): string {
        return path.replace(/^\/home\/[^/]+/, "~");
    }
    function has(all: var, paths: var): bool {
        return paths.every(p => all.includes(p));
    }
    function change_(what: var) {
        change.ask(["liminal", "system", "backup", "set"], JSON.stringify(what));
    }

    SettingNotice {
        text: root.info.installed ? "" : Translation.tr("Backups are not installed. Install the package restic to use them.")
    }

    // ---- nothing yet

    SettingGroup {
        visible: root.info.installed && !root.set
        ColumnLayout {
            Layout.fillWidth: true
            Layout.margins: 28
            spacing: 10
            MaterialSymbol {
                Layout.alignment: Qt.AlignHCenter
                text: "settings_backup_restore"
                iconSize: 44
                color: Appearance.colors.colPrimary
            }
            StyledText {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                text: Translation.tr("Keep a copy of your files on an external disk")
                font.pixelSize: Appearance.font.pixelSize.larger
                color: Appearance.colors.colOnSurface
            }
            StyledText {
                Layout.fillWidth: true
                Layout.maximumWidth: 520
                Layout.alignment: Qt.AlignHCenter
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                text: Translation.tr("If this computer breaks or you delete something by mistake, you will be able to get it back. Copies are encrypted and only what changes is saved each time.")
                color: Appearance.colors.colOnSurfaceVariant
            }
            SettingButton {
                Layout.alignment: Qt.AlignHCenter
                Layout.topMargin: 8
                primary: true
                buttonText: Translation.tr("Choose a disk")
                onClicked: starting.start()
            }
        }
    }

    // ---- how it is

    SettingGroup {
        visible: root.set
        SettingRow {
            icon: root.running ? "sync" : root.last?.error ? "error" : root.last?.when ? "check_circle" : "schedule"
            title: root.running ? (({
                    "copying": Translation.tr("Backing up"), "restoring": Translation.tr("Restoring"), "making-room": Translation.tr("Deleting old copies to make room"), "finishing": Translation.tr("Finishing"), "checking": Translation.tr("Checking that the copies can be read")
                })[root.running.phase] ?? Translation.tr("Preparing…"))
                : root.last?.when ? Translation.tr("Last backup: %1").arg(root.moment(new Date(root.last.when * 1000))) : Translation.tr("There is no backup yet")
            subtitle: {
                if (root.running) return root.running.total > 0 && root.running.bytes !== null ? Translation.tr("%1 of %2").arg(root.size(root.running.bytes)).arg(root.size(root.running.total)) : "";
                if (root.last?.error) return Translation.tr("The last attempt failed: %1.").arg(root.last.error);
                if (root.last?.missed > 0) return Translation.tr("Some files could not be read and were left out: %1").arg(root.last.missed);
                if (!root.last?.when) return root.info.connected ? "" : Translation.tr("It will be made when you connect the disk");
                return root.last.files > 0 ? Translation.tr("%1 files, %2").arg(root.last.files.toLocaleString(Qt.locale(), "f", 0)).arg(root.size(root.last.size)) : "";
            }
            SettingButton {
                visible: !root.running
                primary: true
                enabled: root.info.connected ?? false
                buttonText: Translation.tr("Back up now")
                onClicked: change.ask(["liminal", "system", "backup", "start"])
            }
            SettingButton {
                visible: !!root.running
                buttonText: Translation.tr("Stop")
                onClicked: change.ask(["liminal", "system", "backup", "stop"])
            }
            below: StyledProgressBar {
                visible: (root.running?.percent ?? -1) >= 0
                Layout.fillWidth: true
                valueBarHeight: 6
                value: (root.running?.percent ?? 0) / 100
            }
        }
        SettingRow {
            visible: !root.running && (root.last?.damaged ?? null) !== null
            icon: "heart_broken"
            title: Translation.tr("Some backups are damaged")
            subtitle: Translation.tr("The disk may be failing. Get back what you need and start again on another disk. Detail: %1").arg(root.last?.damaged ?? "")
        }
        SettingRow {
            visible: !root.running && (root.last?.untidy ?? null) !== null
            icon: "auto_delete"
            title: Translation.tr("The old backups cannot be deleted")
            subtitle: Translation.tr("Your files are copied, but the disk will fill up: %1. It will be tried again with the next one.").arg(root.last?.untidy ?? "")
        }
        SettingRow {
            icon: "hard_drive"
            title: root.info.name ?? ""
            subtitle: !root.info.connected ? Translation.tr("Not connected") : root.info.free ? Translation.tr("%1 free of %2").arg(root.size(root.info.free)).arg(root.size(root.info.total)) : Translation.tr("Connected")
            SettingButton {
                buttonText: Translation.tr("Change")
                enabled: !root.running
                onClicked: starting.start()
            }
        }
        SettingChoice {
            icon: "event_repeat"
            title: Translation.tr("How often")
            subtitle: root.info.every === "manual" ? "" : Translation.tr("When the disk is connected")
            value: root.info.every
            options: root.frequencies
            onPicked: value => root.change_({ every: value })
        }
    }

    SettingGroup {
        visible: root.set
        section: "restore"
        title: Translation.tr("Restore files")
        SettingRow {
            icon: "history"
            title: Translation.tr("Get back files or folders")
            subtitle: root.last?.restored?.error ? Translation.tr("The last attempt failed: %1.").arg(root.last.restored.error)
                : root.last?.restored?.missed > 0 ? Translation.tr("Restored %1. Some could not be: %2").arg(root.moment(new Date(root.last.restored.when * 1000))).arg(root.last.restored.missed)
                : root.last?.restored ? Translation.tr("Restored %1").arg(root.moment(new Date(root.last.restored.when * 1000))) + (root.last.restored.to ? ` · ${root.short(root.last.restored.to)}` : "")
                : Translation.tr("As they were on the day you choose")
            SettingButton {
                enabled: (root.info.connected ?? false) && !root.running
                buttonText: Translation.tr("Choose…")
                onClicked: browser.start()
            }
        }
    }

    component Folders: ColumnLayout {
        id: list
        property var chosen: []
        property bool compact: false
        signal wanted(var chosen)
        Layout.fillWidth: true
        spacing: 0
        Repeater {
            // Only what changes is made again: the rest keeps the focus and the click it was getting.
            model: ScriptModel {
                objectProp: "id"
                values: root.folders
            }
            SettingSwitch {
                required property var modelData
                icon: modelData.icon
                title: modelData.name
                subtitle: list.compact || modelData.id === "settings" ? "" : root.short(modelData.paths[0])
                checked: root.has(list.chosen, modelData.paths)
                onChanged: on => list.wanted(on ? [...list.chosen, ...modelData.paths] : list.chosen.filter(p => !modelData.paths.includes(p)))
            }
        }
        Repeater {
            model: ScriptModel {
                values: list.chosen.filter(p => !root.folders.some(f => f.paths.includes(p)))
            }
            SettingRow {
                id: other
                required property string modelData
                icon: "folder"
                title: modelData.split("/").pop()
                subtitle: root.short(modelData)
                SettingButton {
                    symbol: "close"
                    tip: Translation.tr("Stop copying it")
                    onClicked: list.wanted(list.chosen.filter(p => p !== other.modelData))
                }
            }
        }
        SettingButton {
            Layout.leftMargin: 12
            Layout.topMargin: 6
            Layout.bottomMargin: 8
            symbol: "add"
            buttonText: Translation.tr("Another folder…")
            onClicked: {
                folderDialog.then = path => list.wanted([...list.chosen.filter(p => p !== path), path]);
                folderDialog.open();
            }
        }
    }
    FolderDialog {
        id: folderDialog
        property var then: null
        title: Translation.tr("Choose a folder")
        onAccepted: then?.(decodeURIComponent(`${selectedFolder}`.replace(/^file:\/\//, "")))
    }

    SettingGroup {
        visible: root.set
        section: "what"
        title: Translation.tr("What is copied")
        Folders {
            chosen: root.info.include ?? []
            onWanted: chosen => root.change_({ include: chosen })
        }
    }
    SettingGroup {
        visible: root.set
        title: Translation.tr("What is left out")
        description: Translation.tr("The trash, what programs download again by themselves and the folders you say")
        actions: SettingButton {
            symbol: "add"
            buttonText: Translation.tr("Leave out…")
            onClicked: {
                folderDialog.then = path => root.change_({ exclude: [...(root.info.exclude ?? []).filter(p => p !== path), path] });
                folderDialog.open();
            }
        }
        StyledText {
            visible: (root.info.exclude ?? []).length === 0
            Layout.margins: 16
            text: Translation.tr("No folder")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel {
                values: root.info.exclude ?? []
            }
            SettingRow {
                id: left
                required property string modelData
                icon: "folder_off"
                title: root.short(modelData)
                SettingButton {
                    symbol: "close"
                    tip: Translation.tr("Copy it again")
                    onClicked: root.change_({ exclude: root.info.exclude.filter(p => p !== left.modelData) })
                }
            }
        }
    }
    SettingButton {
        visible: root.set
        enabled: !root.running
        danger: true
        buttonText: Translation.tr("Stop making backups…")
        onClicked: stopping.open()
    }
    SettingDialog {
        id: stopping
        title: Translation.tr("Stop making backups?")
        description: Translation.tr("The copies you have will stay on the disk. To use them again you will need their password.")
        acceptText: Translation.tr("Stop making backups")
        danger: true
        onAccepted: {
            stopping.close();
            change.ask(["liminal", "system", "backup", "off"]);
        }
    }

    // ---- starting

    SettingDialog {
        id: starting
        property int step: 0
        property var disk: null
        property var include: []
        property string every: "day"
        readonly property bool existing: starting.disk?.existing ?? false
        dialogWidth: 560
        title: [Translation.tr("Where to keep the copies"), Translation.tr("What to copy"), starting.existing ? Translation.tr("Password of these copies") : Translation.tr("A password for the copies")][starting.step]
        description: starting.step === 2 ? (starting.existing ? Translation.tr("That disk already has copies of yours. Write their password to go on with them.")
            : Translation.tr("It protects them if you lose the disk. Write it down in a safe place: without it nobody will be able to recover the copies, not even you.")) : ""
        cancelText: starting.step === 0 ? Translation.tr("Cancel") : Translation.tr("Go back")
        acceptText: starting.step < 2 ? Translation.tr("Next") : Translation.tr("Start copying")
        acceptEnabled: starting.step === 0 ? starting.disk !== null : starting.step === 1 ? starting.include.length > 0 : first.text !== "" && (starting.existing || first.text === second.text)
        busy: setup.busy
        back: starting.step === 0 ? null : () => {
            starting.error = "";
            starting.step--;
        }

        function start() {
            starting.step = 0;
            starting.disk = null;
            starting.error = "";
            first.text = second.text = "";
            const usual = ["documents", "pictures", "desktop", "music", "videos", "settings"];
            starting.include = root.info.include ?? root.folders.filter(f => usual.includes(f.id)).reduce((all, f) => [...all, ...f.paths], []);
            starting.every = root.info.every ?? "day";
            starting.open();
            finder.ask(["liminal", "system", "backup", "disks"]);
        }
        onAccepted: {
            starting.error = "";
            if (starting.step < 2) {
                starting.step++;
                if (starting.step === 2) Qt.callLater(first.focusInput);
                return;
            }
            setup.ask(["liminal", "system", "backup", "setup"], JSON.stringify({
                disk: starting.disk.id, include: starting.include, exclude: root.info.exclude ?? [], every: starting.every, password: first.text
            }));
        }
        SystemCommand {
            id: finder
            // The one that was chosen may have been taken out, and with only one there is nothing to choose.
            onDone: all => starting.disk = all.find(d => d.id === starting.disk?.id) ?? (all.length === 1 ? all[0] : null)
        }
        SystemCommand {
            id: setup
            onDone: {
                first.text = second.text = "";
                starting.close();
                change.ask(["liminal", "system", "backup", "start"]);
            }
            onFailed: error => starting.error = error
        }
        Timer {
            interval: 2000
            repeat: true
            running: starting.opened && starting.step === 0
            onTriggered: if (!finder.busy) finder.ask(["liminal", "system", "backup", "disks"])
        }

        ColumnLayout {
            visible: starting.step === 0
            Layout.fillWidth: true
            spacing: 2
            RowLayout {
                visible: (finder.result ?? []).length === 0
                Layout.fillWidth: true
                Layout.topMargin: 10
                Layout.bottomMargin: 10
                spacing: 14
                MaterialSymbol {
                    text: "usb"
                    iconSize: 28
                    color: Appearance.colors.colOnSurfaceVariant
                }
                StyledText {
                    Layout.fillWidth: true
                    wrapMode: Text.Wrap
                    text: finder.error || Translation.tr("Connect an external disk or a USB stick and it will appear here. It keeps what it already has.")
                    color: Appearance.colors.colOnSurfaceVariant
                }
            }
            Repeater {
                model: ScriptModel {
                    objectProp: "id"
                    values: finder.result ?? []
                }
                SettingRadio {
                    required property var modelData
                    Layout.leftMargin: -12
                    Layout.rightMargin: -12
                    title: modelData.name
                    subtitle: [modelData.free !== null ? Translation.tr("%1 free of %2").arg(root.size(modelData.free)).arg(root.size(modelData.total)) : root.size(modelData.total),
                        modelData.existing ? Translation.tr("it already has copies of yours") : ""].filter(t => t).join(" · ")
                    active: starting.disk?.id === modelData.id
                    onChosen: starting.disk = modelData
                }
            }
        }
        Folders {
            visible: starting.step === 1
            Layout.leftMargin: -12
            Layout.rightMargin: -12
            compact: true
            chosen: starting.include
            onWanted: chosen => starting.include = chosen
        }
        ColumnLayout {
            visible: starting.step === 2
            Layout.fillWidth: true
            spacing: 14
            SettingField {
                id: first
                label: Translation.tr("Password")
                secret: true
                enabled: !setup.busy
                input.onTextEdited: starting.error = ""
                onAccepted: starting.existing ? starting.submit() : second.focusInput()
            }
            SettingField {
                id: second
                visible: !starting.existing
                label: Translation.tr("Repeat the password")
                secret: true
                enabled: !setup.busy
                problem: second.text !== "" && !first.text.startsWith(second.text) ? Translation.tr("They are not the same") : ""
                onAccepted: starting.submit()
            }
            SettingChoice {
                Layout.leftMargin: -16
                Layout.rightMargin: -12
                title: Translation.tr("How often")
                value: starting.every
                options: root.frequencies
                onPicked: value => starting.every = value
            }
        }
    }

    // ---- getting files back

    SettingDialog {
        id: browser
        property var copies: []
        property string copy: ""
        property string folder: "/"
        property string top: "/" // Up to here they are always folders with only one inside
        property var picked: []
        dialogWidth: 680
        title: Translation.tr("Restore files")
        showAccept: false
        cancelText: Translation.tr("Close")

        function start() {
            browser.error = "";
            browser.picked = [];
            browser.copies = [];
            browser.copy = "";
            entries.result = null;
            browser.open();
            lister.ask(["liminal", "system", "backup", "list"]);
        }
        function choose(copy) {
            browser.copy = copy;
            browser.picked = [];
            // From the folder that holds all the copied ones
            const paths = browser.copies.find(c => c.id === copy).paths.map(p => p.split("/").slice(0, -1));
            const shared = paths.reduce((a, b) => {
                let i = 0;
                while (i < a.length && a[i] === b[i]) i++;
                return a.slice(0, i);
            });
            browser.top = shared.join("/") || "/";
            browser.go(browser.top);
        }
        function go(folder) {
            browser.folder = folder;
            entries.ask(["liminal", "system", "backup", "browse", "--", browser.copy, folder]);
        }
        function restore(to) {
            const args = ["liminal", "system", "backup", "restore", "--background"];
            if (to) args.push("--to", to);
            begin.ask([...args, "--", browser.copy, ...browser.picked]);
        }
        function toggle(path) {
            browser.picked = browser.picked.includes(path) ? browser.picked.filter(p => p !== path) : [...browser.picked, path];
        }
        SystemCommand {
            id: lister
            onDone: all => {
                browser.copies = all;
                if (all.length > 0) browser.choose(all[0].id);
            }
            onFailed: error => browser.error = error
        }
        SystemCommand {
            id: entries
            onFailed: error => browser.error = error
        }
        SystemCommand {
            id: begin
            onDone: {
                browser.close();
                root.refresh();
            }
            onFailed: error => browser.error = error
        }

        SettingChoice {
            Layout.leftMargin: -16
            Layout.rightMargin: -12
            visible: browser.copies.length > 0
            title: Translation.tr("As it was")
            choiceWidth: 320
            value: browser.copy
            options: browser.copies.map(c => ({ name: root.capital(root.moment(new Date(c.when))), value: c.id }))
            onPicked: value => browser.choose(value)
        }
        RowLayout {
            Layout.fillWidth: true
            visible: browser.copies.length > 0
            spacing: 6
            SettingButton {
                symbol: "arrow_upward"
                tip: Translation.tr("Up")
                enabled: browser.folder !== browser.top && !entries.busy
                onClicked: browser.go(browser.folder.slice(0, browser.folder.lastIndexOf("/")) || "/")
            }
            StyledText {
                Layout.fillWidth: true
                text: root.short(browser.folder)
                textFormat: Text.PlainText
                elide: Text.ElideMiddle
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        Rectangle {
            Layout.fillWidth: true
            Layout.preferredHeight: 290
            radius: Appearance.rounding.small
            color: Appearance.colors.colSurfaceContainerLow
            StyledListView {
                id: rows
                anchors { fill: parent; margins: 4 }
                clip: true
                popin: false
                opacity: entries.busy ? 0.5 : 1
                model: entries.result ?? []
                delegate: SettingRow {
                    id: line
                    required property var modelData
                    width: ListView.view.width
                    icon: modelData.dir ? "folder" : "draft"
                    title: modelData.name.replace(/\n/g, " ")
                    subtitle: [modelData.dir ? "" : root.size(modelData.size ?? 0), modelData.when.startsWith("0001") ? "" : root.moment(new Date(modelData.when))].filter(t => t).join(" · ")
                    clickable: modelData.dir
                    tappable: true
                    onClicked: modelData.dir ? browser.go(modelData.path) : browser.toggle(modelData.path)
                    leading: RowLayout {
                        spacing: 6
                        FilesCheck {
                            checked: browser.picked.includes(line.modelData.path)
                            Accessible.name: line.modelData.name
                            onClicked: {
                                browser.toggle(line.modelData.path);
                                checked = Qt.binding(() => browser.picked.includes(line.modelData.path));
                            }
                        }
                        MaterialSymbol {
                            text: line.icon
                            iconSize: 22
                            color: Appearance.colors.colOnSurfaceVariant
                        }
                    }
                }
            }
            MaterialLoadingIndicator {
                anchors.centerIn: parent
                visible: lister.busy || (entries.busy && rows.count === 0)
                loading: visible
            }
            StyledText {
                anchors.centerIn: parent
                visible: !lister.busy && !entries.busy && rows.count === 0
                text: browser.copies.length === 0 ? Translation.tr("There are no copies yet") : Translation.tr("This folder is empty")
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        StyledText {
            Layout.fillWidth: true
            visible: browser.copies.length > 0
            wrapMode: Text.Wrap
            text: browser.picked.length === 0 ? Translation.tr("Mark what you want to get back, or restore everything") : browser.picked.length === 1 ? Translation.tr("1 item chosen") : Translation.tr("%1 items chosen").arg(browser.picked.length)
            color: Appearance.colors.colOnSurfaceVariant
        }
        Flow {
            Layout.fillWidth: true
            visible: browser.copies.length > 0
            spacing: 8
            SettingButton {
                primary: true
                enabled: !begin.busy && !entries.busy
                buttonText: browser.picked.length === 0 ? Translation.tr("Restore everything in its place") : Translation.tr("Restore in its place")
                onClicked: confirming.open()
            }
            SettingButton {
                enabled: !begin.busy && !entries.busy
                buttonText: Translation.tr("In another folder…")
                onClicked: {
                    folderDialog.then = path => browser.restore(path);
                    folderDialog.open();
                }
            }
        }
    }
    SettingDialog {
        id: confirming
        title: Translation.tr("Restore in its place?")
        description: Translation.tr("Files that have changed since then will go back to how they were. New files are not deleted.")
        acceptText: Translation.tr("Restore")
        onAccepted: {
            confirming.close();
            browser.restore("");
        }
    }
}
