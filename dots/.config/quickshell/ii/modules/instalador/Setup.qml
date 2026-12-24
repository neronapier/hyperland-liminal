pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Io
import qs.services
import qs.modules.common
import qs.modules.common.functions

/**
 * What the installer knows and what the user has answered. The pages only show and change this;
 * everything about the disks is decided by `liminal-setup` (contract in os/setup/README.md).
 */
Singleton {
    id: root

    readonly property real mib: 1048576
    readonly property real gib: 1073741824

    // Of what only exists in two: the pictures, the startup menu and the names of the cities.
    readonly property string lang: Translation.languageCode.startsWith("es") ? "es" : "en"
    readonly property var numbers: Qt.locale(root.lang === "es" ? "es_ES" : Translation.languageCode)

    // ---- What can be chosen
    property var info: null
    property string infoError: ""
    property bool loading: true
    readonly property var disks: root.info?.disks ?? []

    // ---- Answers
    property string locale: "en_US.UTF-8"
    property string formats: "en_US.UTF-8"
    property string zone: "UTC"
    property string model: "pc105"
    property string layout: "us"
    property string variant: ""
    property string bootloader: "limine"
    property string diskPath: ""
    property string mode: "" // erase, parallel, replace or manual; parallel ends up as «free» or «shrink»
    property string part: "" // of parallel (empty: the free space) and replace
    property real partSize: 0
    property var manual: []
    property string fs: "btrfs"
    /** Keys of this computer for Secure Boot. Only if the person asks: it writes in the board. */
    property bool secure: false
    property bool encrypt: false
    property string encryptPassword: ""
    property string encryptRepeat: ""
    property bool nvidia: false
    property bool games: false
    property var packages: []
    property string fullName: ""
    property string user: ""
    property bool userEdited: false
    property string hostname: ""
    property bool hostnameEdited: false
    property string password: ""
    property string passwordRepeat: ""
    property bool sameRoot: true
    property string rootPassword: ""
    property string rootRepeat: ""
    property bool autologin: false

    property var keys: ({})
    readonly property bool latin: !root.keys.AD01 || /[a-z]/i.test(root.keys.AD01[0]) || /[a-z]/i.test(root.keys.AC01[0])

    // ---- Disk
    readonly property var disk: root.disks.find(d => d.path === root.diskPath) ?? null
    readonly property real minimum: root.info?.min ?? 20 * root.gib
    readonly property bool encryptReady: !root.encrypt || (root.encryptPassword.length >= 8 && root.encryptPassword === root.encryptRepeat)

    onEncryptReadyChanged: if (root.encrypt && root.mode !== "" && !root.installing && !root.finished)
        root.replan()

    property var planned: null
    property string planError: ""
    property bool planning: false

    function shrinkable(p) {
        return p.path !== "" && p.min_size > 0 && root.maxPartSize(p) >= p.min_size;
    }
    function maxPartSize(p) {
        return p.size - root.minimum;
    }
    function roomy(p) {
        return p.fs === "free" && p.size >= root.minimum;
    }
    // The engine uses the largest hole, so it is the only one that is offered.
    readonly property var hole: (root.disk?.parts ?? []).filter(root.roomy).sort((a, b) => b.size - a.size)[0] ?? null
    function canShare(p) {
        return p.fs === "free" ? p.start === root.hole?.start : root.shrinkable(p);
    }
    function canReplace(p) {
        return p.path !== "" && p.size >= root.minimum;
    }
    readonly property var modes: {
        const d = root.disk;
        if (!d || d.blocked)
            return [];
        const gpt = d.table === "gpt";
        const list = [];
        if (gpt && d.parts.some(p => p.path) && d.parts.some(root.canShare))
            list.push("parallel");
        if (gpt && d.parts.some(root.canReplace))
            list.push("replace");
        return [...list, "erase", "manual"];
    }

    /** Why the disk cannot be shared, or why what it has cannot be shrunk; empty if there is nothing to explain. */
    readonly property string shareProblem: {
        const d = root.disk;
        const used = (d?.parts ?? []).filter(p => p.path);
        if (!d || d.blocked || used.length === 0)
            return "";
        if (d.table === "")
            return "";
        if (d.table !== "gpt")
            return Translation.tr("This disk uses an old partition table (MBR), and sharing it needs GPT.");
        // Other systems first, and then the largest: they are the ones somebody would want to share with.
        const stuck = used.filter(p => p.size >= root.minimum && !root.shrinkable(p)).sort((a, b) => (b.os !== "") - (a.os !== "") || b.size - a.size);
        if (stuck.length > 0)
            return stuck.slice(0, 2).map(p => `${root.partName(p)}: ${p.why || Translation.tr("it does not have enough free space")}`).join(" · ")
                + (stuck.length > 2 ? ` · ${Translation.tr("and %1 more").arg(stuck.length - 2)}` : "");
        return root.modes.includes("parallel") ? "" : Translation.tr("There is no room for %1.").arg(root.size(root.minimum));
    }

    function chooseDisk(path) {
        root.diskPath = path;
        root.manual = [];
        root.chooseMode("");
    }
    function chooseMode(mode) {
        root.mode = mode;
        root.planned = null;
        root.planError = "";
        const parts = root.disk?.parts ?? [];
        const largest = f => parts.filter(f).sort((a, b) => b.size - a.size)[0];
        if (mode === "parallel")
            root.choosePart(root.hole ?? largest(p => root.shrinkable(p) && p.fs !== "ntfs") ?? null); // Shrinking a Windows is never the choice of the program
        else if (mode === "replace")
            root.choosePart(null); // What gets erased is always chosen by the person
        else
            root.replan();
    }
    function choosePart(p) {
        root.part = p?.path ?? "";
        if (p && root.mode === "parallel" && p.fs !== "free")
            root.partSize = root.snap(p, p.size / 2);
        root.planned = null;
        root.planError = "";
        root.replan();
    }
    /** The size with which `p` can stay that is closest to `bytes`. */
    function snap(p, bytes) {
        const step = root.gib / 2;
        const rounded = Math.round(bytes / step) * step;
        return Math.max(p.min_size, Math.min(root.maxPartSize(p), rounded));
    }

    readonly property string engineMode: root.mode !== "parallel" ? root.mode : root.part ? "shrink" : "free"
    readonly property bool diskReady: root.mode !== "" && !(root.mode === "replace" && !root.part) && !(root.mode === "parallel" && !root.part && !root.hole)
    /** What is offered is to shrink a Windows, which is safer from Windows itself. */
    readonly property bool shrinksWindows: root.mode === "parallel" && (root.part ? root.disk?.parts.find(p => p.path === root.part)?.fs === "ntfs" : !root.hole)

    function diskAnswers() {
        return {
            lang: Translation.languageCode,
            disk: root.disk?.path ?? "",
            serial: root.disk?.serial ?? "",
            id: root.disk?.id ?? "",
            size: root.disk?.size ?? 0,
            mode: root.engineMode,
            part: ["shrink", "replace"].includes(root.engineMode) ? root.part : "",
            part_size: root.engineMode === "shrink" ? root.partSize : 0,
            manual: root.mode === "manual" ? root.manual : [],
            fs: root.fs,
            bootloader: root.bootloader,
            secure: root.secure,
            encrypt: root.encrypt && root.encryptReady ? root.encryptPassword : ""
        };
    }
    function answers() {
        return Object.assign(root.diskAnswers(), {
            locale: root.locale,
            formats: root.formats,
            model: root.model,
            layout: root.layout,
            variant: root.variant,
            zone: root.zone,
            hostname: root.hostname,
            name: root.fullName.trim(),
            user: root.user,
            password: root.password,
            root_password: root.sameRoot ? root.password : root.rootPassword,
            autologin: root.autologin,
            nvidia: root.nvidia,
            games: root.games,
            packages: root.packages
        });
    }

    // ---- The engine
    component Call: Process {
        id: call
        property string input: ""
        property bool answered: true
        property var next: null // Only the last request counts
        signal done(var result)

        function ask(args, input) {
            if (call.running || !call.answered) {
                call.next = [args, input];
                return;
            }
            call.command = ["sudo", "-n", "liminal-setup", ...args];
            call.input = input;
            call.answered = false;
            call.stdinEnabled = input !== "";
            call.running = true;
        }
        function finish(text) {
            if (call.answered)
                return;
            call.answered = true;
            if (call.next) {
                const [args, input] = call.next;
                call.next = null;
                call.ask(args, input);
                return;
            }
            let result;
            try {
                result = JSON.parse(text);
            } catch (e) {
                result = { error: Translation.tr("The installer engine did not answer. Try again, or restart from the USB drive.") };
            }
            call.done(result);
        }
        onStarted: {
            if (!call.stdinEnabled)
                return;
            call.write(call.input);
            call.input = "";
            call.stdinEnabled = false; // Closes it, so that the engine stops reading
        }
        onRunningChanged: if (!call.running) // It may not even have started
            Qt.callLater(() => { if (!call.running) call.finish(call.stdout.text); })
        stdout: StdioCollector {}
    }

    function load() {
        root.loading = true;
        infoCall.ask(["data", Translation.languageCode], "");
    }
    readonly property string spoken: Translation.languageCode
    onSpokenChanged: if (root.info)
        root.load()

    Call {
        id: infoCall
        onDone: result => {
            root.loading = false;
            root.infoError = result.error ?? "";
            if (result.error)
                return;
            const byName = list => list.sort((a, b) => a.name.localeCompare(b.name)); // They come in the order of their English names
            byName(result.models);
            byName(result.layouts).forEach(l => byName(l.variants));
            const first = !root.info;
            const last = root.disk;
            const old = JSON.stringify(last);
            const again = root.retry;
            const full = root.planFull;
            root.retry = false;
            root.info = result;
            root.secure = root.secure && result.canSign;
            if (first) {
                root.nvidia = root.online && result.gpus.some(g => g.offer);
                root.packages = result.packages.filter(p => p.default).map(p => p.key);
                if (!result.bootloaders.includes(root.bootloader))
                    root.bootloader = result.bootloaders[0] ?? "";
                const chosen = lastLocale.text().trim();
                if (result.locales.some(l => l.key === chosen))
                    root.chooseLocale(chosen);
                else if (root.lang === "es" && result.locales.some(l => l.key === "es_ES.UTF-8"))
                    root.chooseLocale("es_ES.UTF-8");
            }
            const same = JSON.stringify(root.disk) === old;
            if (!root.disk || root.disk.blocked)
                root.chooseDisk(result.disks.find(d => !d.blocked)?.path ?? "");
            else if (!same) {
                root.chooseDisk(root.diskPath);
                if (again && ["serial", "size", "model"].every(k => root.disk[k] === last[k])) {
                    root.mode = "erase";
                    root.replan(full);
                }
            }
        }
    }
    // The network has just changed: it takes a moment to have Internet.
    Timer {
        id: networkTimer
        interval: 2500
        onTriggered: if (root.info && !root.installing) root.load()
    }
    Connections {
        target: Network
        function onEthernetChanged() { networkTimer.restart(); }
        function onWifiStatusChanged() { networkTimer.restart(); }
    }
    readonly property bool online: (root.info?.online ?? false)
    onOnlineChanged: if (!root.online) {
        root.nvidia = false;
        root.games = false;
    }

    property bool planFull: false
    function replan(full = false) {
        root.planFull = full;
        if (!root.diskReady) {
            root.planning = false;
            return;
        }
        root.planning = true;
        planTimer.restart();
    }
    Timer {
        id: planTimer
        interval: 60
        onTriggered: planCall.ask(["plan"], JSON.stringify(root.planFull ? root.answers() : root.diskAnswers()))
    }
    Call {
        id: planCall
        onDone: result => {
            if (planTimer.running) // Something has changed since
                return;
            root.planning = false;
            root.planError = root.sentence(result.error ?? "");
            root.planned = result.error ? null : result;
        }
    }

    /** What the disk will look like, already with the size that is being dragged. */
    readonly property var after: {
        const parts = root.planned?.after ?? [];
        if (root.engineMode !== "shrink")
            return parts;
        const kept = parts.find(p => p.path === root.part);
        const change = kept ? kept.size - root.partSize : 0;
        if (change === 0)
            return parts;
        return parts.map(p => {
            if (p.path === root.part)
                return Object.assign({}, p, { size: root.partSize });
            if (p.new && p.mount === "/")
                return Object.assign({}, p, { start: p.start - change, size: p.size + change });
            return p.new ? Object.assign({}, p, { start: p.start - change }) : p;
        });
    }

    // ---- Installing
    property bool installing: false
    property bool cancelling: false
    property bool finished: false
    property string installError: ""
    property var warnings: [] // what went wrong without stopping the installation
    property string logPath: ""
    property bool signed: false // the board has kept the keys
    /** Of the encrypted disk. It is only here until the person has kept it. */
    property string recovery: ""
    property int step: 0
    property int stepCount: 0
    property string stepText: ""
    property int percent: 0
    readonly property ListModel log: ListModel {}
    function logged(line) {
        root.log.append({ line: line });
        if (root.log.count > 4000)
            root.log.remove(0, 1000);
    }

    /** The disk has changed because of us. Erasing all of it is still the same; for the rest, the parts are no longer those. */
    property bool retry: false
    /** An installation has been started since the window was opened. */
    property bool tried: false

    function install() {
        root.installing = true;
        root.tried = true;
        root.cancelling = false;
        root.finished = false;
        root.installError = "";
        root.warnings = [];
        root.recovery = "";
        root.signed = false;
        root.step = 0;
        root.percent = 0;
        root.stepCount = 0;
        root.log.clear();
        root.stepText = Translation.tr("Getting ready…");
        runCall.input = JSON.stringify(root.answers());
        runCall.stdinEnabled = true;
        runCall.running = true;
    }
    function cancelInstall() {
        root.cancelling = true;
        cancelCall.ask(["cancel", Translation.languageCode], "");
    }
    Call {
        id: cancelCall
        onDone: result => {
            if (result.error && root.installing) {
                root.cancelling = false;
                root.logged(result.error);
            }
            if (!root.installing && !root.finished)
                root.load();
        }
    }
    function handleEvent(line) {
        let e;
        try {
            e = JSON.parse(line);
        } catch (error) {
            root.logged(line);
            return;
        }
        if (e.step !== undefined) {
            root.step = e.step;
            root.stepCount = e.of;
            root.stepText = e.text;
            root.logged(`— ${e.text}`);
        }
        if (e.percent !== undefined)
            root.percent = e.percent;
        if (e.error !== undefined) {
            root.installError = e.error;
            root.logPath = e.log ?? "";
            root.logged(e.error);
        } else if (e.log !== undefined) {
            root.logged(e.log);
        }
        if (e.recovery !== undefined)
            root.recovery = e.recovery;
        if (e.done) {
            root.warnings = (e.warnings ?? []).map(root.sentence);
            root.signed = e.signed ?? false;
            root.finished = true;
        }
    }
    Process {
        id: runCall
        property string input: ""
        command: ["sudo", "-n", "liminal-setup", "run"]
        onStarted: {
            write(input);
            input = "";
            stdinEnabled = false;
        }
        stdout: SplitParser {
            onRead: line => root.handleEvent(line)
        }
        stderr: SplitParser {
            onRead: line => root.logged(line)
        }
        onRunningChanged: {
            if (running || !root.installing)
                return;
            // The last lines can arrive after the end of the process.
            Qt.callLater(() => {
                root.installing = false;
                root.cancelling = false;
                root.retry = !root.finished && root.mode === "erase";
                if (!root.finished && !root.installError) {
                    root.installError = Translation.tr("The installer stopped before finishing.");
                    cancelCall.ask(["cancel", Translation.languageCode], ""); // It may have left something open; then it looks at the disks
                } else if (!root.finished) // The disk may be another one now, and what was chosen no longer makes sense
                    root.load();
                if (root.finished)
                    root.forgetPasswords();
            });
        }
    }
    function forgetPasswords() {
        for (const p of ["password", "passwordRepeat", "rootPassword", "rootRepeat", "encryptPassword", "encryptRepeat"])
            root[p] = "";
    }

    // ---- Language, place and keyboard
    // The window keeps its language if it is closed and opened again; this keeps the rest in agreement.
    FileView {
        id: lastLocale
        path: `${FileUtils.trimFileProtocol(Directories.state)}/user/setup_locale.txt`
        printErrors: false
        blockLoading: true
    }
    readonly property var localeNames: {
        // Georgian has capitals only for whole words
        const capital = s => /^[\u10d0-\u10ff]/.test(s) ? s : s.charAt(0).toUpperCase() + s.slice(1);
        return (root.info?.locales ?? []).map(l => {
            const code = l.key.split(".")[0];
            const q = Qt.locale(code);
            if (q.name !== code || !q.nativeLanguageName || !q.nativeTerritoryName)
                return { key: l.key, name: l.name, search: code };
            const language = q.nativeLanguageName.split(" (")[0];
            // Qt says «español de España» or «American English» for some
            const plain = { es: "español", en: "English", pt: "português", fr: "français", de: "Deutsch", zh: "中文" }[code.split("_")[0]] ?? language;
            return { key: l.key, name: `${capital(plain)} (${q.nativeTerritoryName})`, search: code };
        }).sort((a, b) => a.name.localeCompare(b.name));
    }
    function localeName(key) {
        return root.localeNames.find(l => l.key === key)?.name ?? key;
    }
    function country(locale) {
        return (locale.split(".")[0].split("_")[1] ?? "").slice(0, 2);
    }

    /** The language of the window, and with it everything it lets one guess. */
    function chooseLocale(key) {
        root.locale = key;
        root.formats = key;
        lastLocale.setText(key);
        Config.options.language.ui = Translation.variantOf(key.split(/[.@]/)[0]) ?? "en_US";
        const here = root.country(key);
        const zone = (root.info?.zones ?? []).find(z => z.country === here);
        if (zone && root.zoneInfo?.country !== here)
            root.zone = ({ US: "America/New_York", MX: "America/Mexico_City", AR: "America/Argentina/Buenos_Aires", BR: "America/Sao_Paulo", ES: "Europe/Madrid", AU: "Australia/Sydney", CA: "America/Toronto", RU: "Europe/Moscow", CL: "America/Santiago", EC: "America/Guayaquil", CN: "Asia/Shanghai", PT: "Europe/Lisbon", DE: "Europe/Berlin", NZ: "Pacific/Auckland" })[here] ?? zone.key;
        root.chooseLayout(root.layoutOf(key));
    }
    property bool localeChosen: false // By the person, who may want one that is not of where they are

    /** Whoever lives in Lima and reads Spanish expects that of Peru. */
    function chooseZone(key) {
        root.zone = key;
        const near = `${root.locale.split("_")[0]}_${root.zoneInfo?.country}.UTF-8`;
        if (root.localeChosen || !(root.info?.locales ?? []).some(l => l.key === near))
            return;
        root.locale = near;
        root.formats = near;
        lastLocale.setText(near);
    }
    /** Cities whose name changes in Spanish; the rest are the same in both. */
    readonly property var cities: ({
        "Africa/Algiers": "Argel", "Africa/Cairo": "El Cairo", "Africa/Johannesburg": "Johannesburgo", "Africa/Khartoum": "Jartum", "Africa/Tripoli": "Trípoli", "Africa/Tunis": "Túnez",
        "America/Bogota": "Bogotá", "America/Asuncion": "Asunción", "America/Belem": "Belém", "America/Cancun": "Cancún", "America/Havana": "La Habana", "America/Mazatlan": "Mazatlán", "America/Merida": "Mérida", "America/Mexico_City": "Ciudad de México", "America/New_York": "Nueva York", "America/Panama": "Panamá", "America/Sao_Paulo": "São Paulo", "America/Argentina/Cordoba": "Argentina / Córdoba", "America/Argentina/Rio_Gallegos": "Argentina / Río Gallegos", "America/Argentina/Tucuman": "Argentina / Tucumán", "America/Bahia_Banderas": "Bahía de Banderas", "America/Ciudad_Juarez": "Ciudad Juárez", "America/Los_Angeles": "Los Ángeles", "America/Curacao": "Curazao", "America/Martinique": "Martinica", "America/Guadeloupe": "Guadalupe",
        "Asia/Baghdad": "Bagdad", "Asia/Damascus": "Damasco", "Asia/Dhaka": "Daca", "Asia/Dubai": "Dubái", "Asia/Jerusalem": "Jerusalén", "Asia/Kolkata": "Calcuta", "Asia/Muscat": "Mascate", "Asia/Pyongyang": "Pionyang", "Asia/Riyadh": "Riad", "Asia/Seoul": "Seúl", "Asia/Shanghai": "Shanghái", "Asia/Singapore": "Singapur", "Asia/Taipei": "Taipéi", "Asia/Tehran": "Teherán", "Asia/Tokyo": "Tokio", "Asia/Yerevan": "Ereván", "Asia/Kathmandu": "Katmandú",
        "Atlantic/Canary": "Canarias", "Atlantic/Cape_Verde": "Cabo Verde", "Atlantic/Faroe": "Islas Feroe", "Atlantic/Reykjavik": "Reikiavik", "Atlantic/Stanley": "Puerto Argentino / Stanley",
        "Europe/Amsterdam": "Ámsterdam", "Europe/Athens": "Atenas", "Europe/Belgrade": "Belgrado", "Europe/Berlin": "Berlín", "Europe/Brussels": "Bruselas", "Europe/Bucharest": "Bucarest", "Europe/Chisinau": "Chisináu", "Europe/Copenhagen": "Copenhague", "Europe/Dublin": "Dublín", "Europe/Istanbul": "Estambul", "Europe/Kyiv": "Kiev", "Europe/Lisbon": "Lisboa", "Europe/Ljubljana": "Liubliana", "Europe/London": "Londres", "Europe/Luxembourg": "Luxemburgo", "Europe/Monaco": "Mónaco", "Europe/Moscow": "Moscú", "Europe/Paris": "París", "Europe/Prague": "Praga", "Europe/Rome": "Roma", "Europe/Sofia": "Sofía", "Europe/Stockholm": "Estocolmo", "Europe/Tallinn": "Tallin", "Europe/Vatican": "Vaticano", "Europe/Vienna": "Viena", "Europe/Vilnius": "Vilna", "Europe/Warsaw": "Varsovia", "Europe/Zurich": "Zúrich",
        "Indian/Maldives": "Maldivas", "Indian/Mauritius": "Mauricio", "Indian/Reunion": "Reunión", "Pacific/Easter": "Isla de Pascua", "Pacific/Galapagos": "Galápagos",
    })
    function cityName(zone) {
        return (root.lang === "es" ? root.cities[zone] : undefined) ?? zone.slice(zone.indexOf("/") + 1).replace(/_/g, " ").replace(/\//g, " / ");
    }
    readonly property var zoneInfo: (root.info?.zones ?? []).find(z => z.key === root.zone) ?? null
    function layoutOf(locale) {
        const [language, territory] = locale.split(".")[0].split("_");
        if (language === "es")
            return territory === "ES" ? "es" : "latam";
        if (language === "en")
            return territory === "GB" ? "gb" : "us";
        const guess = ({ ar: "ara", sr: "rs", ja: "jp", ko: "kr", zh: "cn" })[language] ?? (territory ?? "").toLowerCase();
        return (root.info?.layouts ?? []).some(l => l.key === guess) ? guess : "us";
    }
    readonly property var layoutInfo: (root.info?.layouts ?? []).find(l => l.key === root.layout) ?? null

    function chooseLayout(layout, variant = "") {
        root.layout = layout;
        root.variant = variant;
        keyTimer.restart();
    }
    onModelChanged: keyTimer.restart()
    Timer {
        id: keyTimer
        interval: 40
        onTriggered: keysCall.ask(["keys", root.layout, ...(root.variant ? [root.variant] : [])], "")
    }
    Call {
        id: keysCall
        onDone: result => {
            if (!result.error)
                root.keys = result;
            root.applyKeyboard();
        }
    }
    function applyKeyboard() {
        const safe = s => s.replace(/[^\w-]/g, "");
        // Without Latin letters neither the user name nor many passwords could be typed. As the engine leaves it.
        const layout = (root.latin ? "" : "us,") + safe(root.layout);
        const variant = (root.latin ? "" : ",") + safe(root.variant);
        const options = root.latin ? "" : "grp:alt_shift_toggle";
        Quickshell.execDetached(["hyprctl", "eval", `hl.config({ input = { kb_model = "${safe(root.model)}", kb_layout = "${layout}", kb_variant = "${variant}", kb_options = "${options}" } })`]);
    }

    // ---- The user
    function plain(s) {
        return s.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
    }
    onFullNameChanged: {
        const word = root.plain(root.fullName).split(/\s+/)[0].replace(/[^a-z0-9_-]/g, "").replace(/^[^a-z]+/, "").slice(0, 32);
        if (!root.userEdited)
            root.user = word;
    }
    onUserChanged: if (!root.hostnameEdited)
        root.hostname = root.user ? `${root.user.replace(/[^a-z0-9-]/g, "").slice(0, 60)}-pc` : ""

    // ---- How things are written
    function size(bytes) {
        if (bytes >= 1024 * root.gib)
            return `${(bytes / root.gib / 1024).toLocaleString(root.numbers, "f", 2)} TiB`;
        if (bytes >= root.gib)
            return `${(bytes / root.gib).toLocaleString(root.numbers, "f", Math.round(bytes / root.gib * 10) % 10 === 0 ? 0 : 1)} GiB`;
        return `${Math.round(bytes / root.mib).toLocaleString(root.numbers, "f", 0)} MiB`;
    }
    function fsName(fs) {
        return ({ vfat: "FAT32", fat32: "FAT32", ntfs: "NTFS", btrfs: "Btrfs", ext4: "ext4", ext3: "ext3", xfs: "XFS", f2fs: "F2FS", exfat: "exFAT", crypto_LUKS: Translation.tr("Encrypted"), swap: Translation.tr("Swap"), linux_raid_member: "RAID", LVM2_member: "LVM", free: "—" })[fs] ?? (fs || Translation.tr("Unknown"));
    }
    function isBoot(mount) {
        return ["/boot", "/boot/efi", "/efi"].includes(mount);
    }
    function partName(p) {
        if (p.fs === "free")
            return Translation.tr("Free space");
        if (p.mount === "/")
            return "Liminal OS";
        if (p.new && root.isBoot(p.mount))
            return Translation.tr("Boot");
        return p.os || p.path.replace("/dev/", "");
    }
    function diskName(d) {
        const name = d.path.replace("/dev/", "");
        return `${d.model || Translation.tr("Disk")} · ${root.size(d.size)} (${name})`;
    }

    /** Hues around the accent, so that they can be told apart without leaving the palette. Red is only for what is lost. */
    readonly property var partColors: {
        const accent = Appearance.colors.colPrimary;
        const dark = Appearance.m3colors.darkmode;
        const away = h => Math.abs(((h - accent.hslHue + 1.5) % 1) - 0.5) > 0.08;
        return [0.58, 0.12, 0.77, 0.47, 0.87, 0.30, 0.67].filter(away).map(h => Qt.hsla(h, dark ? 0.42 : 0.45, dark ? 0.66 : 0.52, 1));
    }
    /** The engine writes its messages without a capital, as they go after «error:» in a console. */
    function sentence(text) {
        return text ? text.charAt(0).toUpperCase() + text.slice(1) : "";
    }
    function partColor(p) {
        if (p.fs === "free")
            return Appearance.colors.colSurfaceContainerHighest;
        if (p.mount === "/")
            return Appearance.colors.colPrimary;
        const known = (root.disk?.parts ?? []).filter(q => q.path).findIndex(q => q.path === p.path && q.start === p.start);
        if (p.new && (known < 0 || root.isBoot(p.mount)))
            return root.isBoot(p.mount) ? ColorUtils.mix(Appearance.colors.colPrimary, Appearance.m3colors.m3background, 0.55) : root.partColors[(root.partColors.length - 1 - (p.order ?? 0) % root.partColors.length)];
        return root.partColors[Math.max(0, known) % root.partColors.length];
    }
}
