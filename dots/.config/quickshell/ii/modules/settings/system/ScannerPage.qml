pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** Scans pages and saves them together in a PDF or each one in its image. */
SettingPage {
    id: root
    title: Translation.tr("Scanner")
    losing: scanning.running && root.pages.length === 0 ? Translation.tr("The page that is being scanned will be lost.")
        : root.pages.length === 1 ? Translation.tr("The page you have scanned is not saved and will be lost.")
        : root.pages.length > 1 ? Translation.tr("The %1 pages you have scanned are not saved and will be lost.").arg(root.pages.length) : ""
    function discard() {
        root.cancelled = true;
        scanning.running = false;
        root.pages = [];
        Quickshell.execDetached(["liminal", "system", "scanner", "forget"]);
    }

    readonly property var scanners: finder.result?.scanners ?? []
    property string device: ""
    readonly property var able: options.result
    property string mode: ""
    property string source: ""
    property int dots: 300
    property string paper: "A4"
    property string format: "pdf"
    property var pages: [] // {file, dots}
    property string savedTo: ""
    readonly property var papers: ({ "A4": [210, 297], "Letter": [215.9, 279.4], "A5": [148, 210], "photo": [100, 150] })

    SystemCommand {
        id: finder
        onDone: r => {
            if (r.scanners.length > 0 && !r.scanners.some(s => s.id === root.device)) root.choose(r.scanners[0].id);
        }
    }
    SystemCommand {
        id: options
        onDone: r => {
            // Colour if there is, 300 dots, and the glass first
            const color = r.mode?.values.find(v => /colou?r/i.test(v));
            root.mode = color ?? r.mode?.default ?? "";
            root.source = r.source?.default ?? "";
            root.dots = r.resolutions.includes(300) ? 300 : r.resolutions[r.resolutions.length - 1] ?? 0;
        }
        onFailed: error => root.error = error
    }
    errorSource: work
    onErrorClosed: root.error = ""
    SystemCommand { id: work }

    function choose(device: string) {
        root.device = device;
        options.result = null;
        options.ask(["liminal", "system", "scanner", "options", "--", device]);
    }
    function search() {
        finder.ask(["liminal", "system", "scanner"]);
    }
    Component.onCompleted: root.search()
    Component.onDestruction: scanning.running = false

    // What the drivers call each thing, in the language of the person.
    function called(value: string): string {
        const v = value.toLowerCase();
        if (/colou?r/.test(v)) return Translation.tr("Color");
        if (/gr[ae]y/.test(v)) return Translation.tr("Grays");
        if (/lineart|black|binary|halftone/.test(v)) return Translation.tr("Black and white");
        if (/flatbed|platen/.test(v)) return Translation.tr("Glass");
        if (/duplex/.test(v)) return Translation.tr("Feeder, both sides");
        if (/adf|feeder/.test(v)) return Translation.tr("Feeder");
        return value;
    }
    function named(values: var): var {
        const seen = {};
        return (values ?? []).map(v => {
            const name = root.called(v);
            seen[name] = (seen[name] ?? 0) + 1;
            return { name: seen[name] > 1 ? `${name} (${v})` : name, value: v };
        });
    }

    property int progress: -1
    Process {
        id: scanning
        stdout: SplitParser {
            onRead: line => {
                const m = JSON.parse(line);
                if (m.file) {
                    root.pages = [...root.pages, { file: m.file, dots: root.asked, turn: 0 }];
                    root.savedTo = "";
                } else root.progress = m.progress;
            }
        }
        stderr: StdioCollector { id: scanError }
        onExited: code => {
            root.progress = -1;
            const text = scanError.text.trim().split("\n").pop().replace(/^liminal: /, "");
            if (code !== 0 && !root.cancelled) root.error = text.charAt(0).toUpperCase() + text.slice(1);
        }
    }
    property bool cancelled: false
    property int asked: 0 // The dots of the page in progress
    function scan() {
        root.asked = root.dots;
        root.error = "";
        root.cancelled = false;
        root.progress = 0;
        const [w, h] = root.papers[root.paper];
        const size = `${Math.min(w, root.able?.width ?? w)}x${Math.min(h, root.able?.height ?? h)}`;
        scanning.exec(["liminal", "system", "scanner", "scan", "--mode", root.mode, "--source", root.source, "--resolution", `${root.dots}`, "--size", size, "--", root.device]);
    }
    function save() {
        const dots = root.pages.map(p => p.dots || 300).join(",");
        work.ask(["liminal", "system", "scanner", "save", root.format, dots, ...root.pages.map(p => p.file)], "", file => {
            root.savedTo = file;
            root.pages = [];
            work.ask(["liminal", "system", "scanner", "forget"]);
        });
    }

    titleActions: SettingButton {
        symbol: "refresh"
        tip: Translation.tr("Search again")
        enabled: !finder.busy && !scanning.running
        onClicked: root.search()
    }

    SettingNotice {
        icon: "check_circle"
        text: root.savedTo ? Translation.tr("Saved in %1").arg(root.savedTo.replace(/^\/home\/[^/]+/, "~")) : ""
        SettingButton {
            colBackground: "transparent"
            buttonText: Translation.tr("Open")
            onClicked: Quickshell.execDetached(["xdg-open", root.savedTo])
        }
        SettingButton {
            colBackground: "transparent"
            buttonText: Translation.tr("Show in its folder")
            onClicked: work.ask(["liminal", "files", "open", "--select", "--", root.savedTo])
        }
    }

    SettingGroup {
        visible: finder.busy && root.scanners.length === 0 || root.scanners.length === 0
        RowLayout {
            visible: finder.busy
            Layout.margins: 20
            spacing: 14
            MaterialLoadingIndicator {
                loading: visible
                implicitSize: 32
            }
            StyledText {
                Layout.fillWidth: true
                text: Translation.tr("Looking for scanners in the network and in the USB ports…")
                wrapMode: Text.Wrap
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        ColumnLayout {
            visible: !finder.busy
            Layout.fillWidth: true
            Layout.margins: 28
            spacing: 6
            MaterialSymbol {
                Layout.alignment: Qt.AlignHCenter
                text: "document_scanner"
                iconSize: 40
                color: Appearance.colors.colOnSurfaceVariant
            }
            StyledText {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                text: finder.result?.installed === false ? Translation.tr("Scanning is not installed. Install the packages sane and sane-airscan to use it.") : Translation.tr("No scanner has been found")
                wrapMode: Text.Wrap
                color: Appearance.colors.colOnSurface
            }
            StyledText {
                Layout.fillWidth: true
                visible: finder.result?.installed !== false
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                text: finder.error || Translation.tr("Turn it on, connect it by cable or to the same network as this computer, and search again")
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
    }

    SettingGroup {
        visible: root.scanners.length > 0
        SettingChoice {
            visible: root.scanners.length > 1
            enabled: !scanning.running
            icon: "scanner"
            title: Translation.tr("Scanner")
            choiceWidth: 300
            value: root.device
            options: root.scanners.map(s => ({ name: s.name, value: s.id }))
            onPicked: value => root.choose(value)
        }
        SettingRow {
            visible: root.scanners.length === 1
            icon: "scanner"
            title: root.scanners[0]?.name ?? ""
            subtitle: root.scanners[0]?.network ? Translation.tr("In the network") : Translation.tr("Connected by cable")
        }
        SettingChoice {
            visible: (root.able?.source?.values.length ?? 0) > 1
            enabled: !scanning.running
            icon: "input"
            title: Translation.tr("From")
            value: root.source
            options: root.named(root.able?.source?.values)
            onPicked: value => root.source = value
        }
        SettingChoice {
            visible: (root.able?.mode?.values.length ?? 0) > 1
            enabled: !scanning.running
            icon: "palette"
            title: Translation.tr("Color")
            value: root.mode
            options: root.named(root.able?.mode?.values)
            onPicked: value => root.mode = value
        }
        SettingChoice {
            visible: (root.able?.resolutions.length ?? 0) > 1
            enabled: !scanning.running
            icon: "high_quality"
            title: Translation.tr("Quality")
            value: root.dots
            options: (root.able?.resolutions ?? []).map(r => ({ name: Translation.tr("%1 dots per inch").arg(r) + (r === 150 ? ` · ${Translation.tr("text")}` : r === 300 ? ` · ${Translation.tr("normal")}` : r === 600 ? ` · ${Translation.tr("photos")}` : ""), value: r }))
            choiceWidth: 280
            onPicked: value => root.dots = value
        }
        SettingChoice {
            enabled: !scanning.running
            icon: "crop_portrait"
            title: Translation.tr("Size")
            value: root.paper
            options: [{ name: "A4", value: "A4" }, { name: Translation.tr("Letter"), value: "Letter" }, { name: "A5", value: "A5" }, { name: Translation.tr("Photo, 10 × 15 cm"), value: "photo" }]
            onPicked: value => root.paper = value
        }
    }

    RowLayout {
        visible: root.scanners.length > 0
        Layout.fillWidth: true
        spacing: 14
        SettingButton {
            visible: !scanning.running
            implicitHeight: 44
            primary: true
            symbol: "document_scanner"
            enabled: options.loaded && !options.busy && !work.busy
            buttonText: root.pages.length > 0 ? Translation.tr("Scan another page") : Translation.tr("Scan")
            onClicked: root.scan()
        }
        SettingButton {
            visible: scanning.running
            implicitHeight: 44
            buttonText: Translation.tr("Cancel")
            onClicked: {
                root.cancelled = true;
                scanning.running = false;
            }
        }
        StyledProgressBar {
            visible: scanning.running
            Layout.fillWidth: true
            valueBarHeight: 6
            value: Math.max(0, root.progress) / 100
        }
        Item { Layout.fillWidth: !scanning.running }
    }

    SettingGroup {
        visible: root.pages.length > 0
        title: root.pages.length === 1 ? Translation.tr("1 page") : Translation.tr("%1 pages").arg(root.pages.length)
        actions: [
            ConfigSelectionArray {
                Layout.fillWidth: false
                Layout.preferredWidth: implicitWidth
                currentValue: root.format
                options: [{ displayName: "PDF", value: "pdf" }, { displayName: "JPG", value: "jpg" }, { displayName: "PNG", value: "png" }]
                onSelected: value => root.format = value
            },
            SettingButton {
                primary: true
                enabled: !work.busy && !scanning.running
                buttonText: work.busy ? Translation.tr("Saving…") : Translation.tr("Save")
                onClicked: root.save()
            }
        ]
        Flow {
            Layout.fillWidth: true
            Layout.margins: 12
            spacing: 12
            Repeater {
                model: root.pages
                Column {
                    id: sheet
                    required property var modelData
                    required property int index
                    spacing: 4
                    Rectangle {
                        width: 156
                        height: 210
                        radius: Appearance.rounding.verysmall
                        color: Appearance.colors.colSurfaceContainerHighest
                        Image {
                            anchors { fill: parent; margins: 6 }
                            source: `file://${sheet.modelData.file}?${sheet.modelData.turn}`
                            cache: false
                            asynchronous: true
                            sourceSize: Qt.size(400, 400)
                            fillMode: Image.PreserveAspectFit
                        }
                    }
                    Row {
                        anchors.horizontalCenter: parent.horizontalCenter
                        StyledText {
                            anchors.verticalCenter: parent.verticalCenter
                            text: sheet.index + 1
                            leftPadding: Translation.rightToLeft ? 6 : 0
                            rightPadding: Translation.rightToLeft ? 0 : 6
                            color: Appearance.colors.colOnSurfaceVariant
                        }
                        SettingButton {
                            symbol: "rotate_right"
                            tip: Translation.tr("Rotate right")
                            enabled: !work.busy
                            onClicked: work.ask(["liminal", "view", "save", "--rotate", "90", "--", sheet.modelData.file], "", () => root.pages = root.pages.map((p, i) => i === sheet.index ? Object.assign({}, p, { turn: p.turn + 1 }) : p))
                        }
                        SettingButton {
                            symbol: "delete"
                            tip: Translation.tr("Remove this page")
                            enabled: !work.busy
                            onClicked: {
                                removing.file = sheet.modelData.file;
                                removing.open();
                            }
                        }
                    }
                }
            }
        }
    }

    SettingDialog {
        id: removing
        property string file: ""
        title: Translation.tr("Remove this page?")
        description: Translation.tr("To have it again you will have to scan it again.")
        acceptText: Translation.tr("Remove")
        danger: true
        onAccepted: {
            removing.close();
            root.pages = root.pages.filter(p => p.file !== removing.file);
        }
    }
}
