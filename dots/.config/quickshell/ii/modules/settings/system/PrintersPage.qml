pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** Printers, what they are printing and adding another one. */
SettingPage {
    id: root
    title: Translation.tr("Printers")
    loading: !status.loaded && status.error === ""
    errorSource: change

    readonly property bool installed: status.result?.installed ?? true
    readonly property var printers: status.result?.printers ?? []
    readonly property var jobs: status.result?.jobs ?? []
    property string shown: "" // The one that is open

    SystemCommand { id: status }
    SystemCommand {
        id: change
        onDone: root.refresh()
        onFailed: root.refresh()
    }
    function refresh() {
        if (!status.busy) status.ask(["liminal", "system", "printers"]);
    }
    Component.onCompleted: root.refresh()
    Timer {
        interval: root.jobs.length > 0 ? 1500 : 5000
        repeat: true
        running: root.visible && root.installed
        onTriggered: root.refresh()
    }

    // Names that printers give to what happens to them; the ending says how serious it is.
    function reason(text: string): string {
        const known = {
            "media-empty": Translation.tr("No paper"), "media-needed": Translation.tr("No paper"), "media-low": Translation.tr("Little paper left"), "media-jam": Translation.tr("Paper jam"),
            "toner-empty": Translation.tr("No toner"), "toner-low": Translation.tr("Little toner left"), "marker-supply-empty": Translation.tr("No ink"), "marker-supply-low": Translation.tr("Little ink left"),
            "door-open": Translation.tr("A door is open"), "cover-open": Translation.tr("The cover is open"), "offline": Translation.tr("Turned off or not connected"), "connecting-to-device": Translation.tr("Connecting…"),
            "paused": Translation.tr("Paused"), "output-area-full": Translation.tr("The output tray is full"), "output-tray-missing": Translation.tr("The output tray is missing")
        };
        return known[text.replace(/-(report|warning|error)$/, "")] ?? "";
    }
    function condition(p: var): string {
        const why = [...new Set(p.reasons.map(root.reason).filter(t => t))].join(" · ");
        if (p.state === "stopped" || !p.accepting) return why || Translation.tr("Stopped after an error");
        if (p.state === "printing") return why || Translation.tr("Printing");
        return why || Translation.tr("Ready");
    }
    function ink(p: var): string {
        return p.inks.filter(i => i.level <= 10).length > 0 ? Translation.tr("Ink running out") : "";
    }

    SettingNotice {
        text: !root.installed ? Translation.tr("Printing is not installed. Install the package cups to use it.") : status.result?.error ? status.error || root.sentence(status.result.error) : ""
        error: root.installed
    }
    function sentence(text: string): string {
        return text.charAt(0).toUpperCase() + text.slice(1);
    }

    SettingGroup {
        visible: root.installed
        section: "printers"
        actions: SettingButton {
            symbol: "add"
            buttonText: Translation.tr("Add a printer")
            onClicked: adding.start()
        }
        title: Translation.tr("My printers")
        ColumnLayout {
            visible: root.printers.length === 0
            Layout.fillWidth: true
            Layout.margins: 28
            spacing: 6
            MaterialSymbol {
                Layout.alignment: Qt.AlignHCenter
                text: "print"
                iconSize: 40
                color: Appearance.colors.colOnSurfaceVariant
            }
            StyledText {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                text: Translation.tr("There are no printers yet")
                color: Appearance.colors.colOnSurface
            }
            StyledText {
                Layout.fillWidth: true
                horizontalAlignment: Text.AlignHCenter
                wrapMode: Text.Wrap
                text: Translation.tr("Turn yours on, connect it by cable or to the same network, and add it")
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        Repeater {
            // Only what changes is made again: the rest keeps the focus and the click it was getting.
            model: ScriptModel {
                values: root.printers.map(p => p.id)
            }
            ColumnLayout {
                id: entry
                required property string modelData
                readonly property var printer: root.printers.find(p => p.id === modelData) ?? { inks: [], reasons: [], papers: [], name: "", accepting: true }
                readonly property bool open: root.shown === modelData
                readonly property bool stopped: printer.state === "stopped" || !printer.accepting
                Layout.fillWidth: true
                spacing: 0
                SettingRow {
                    icon: entry.stopped ? "print_error" : "print"
                    title: entry.printer.name
                    subtitle: [entry.printer.default ? Translation.tr("Default") : "", root.condition(entry.printer), root.ink(entry.printer)].filter(t => t).join(" · ")
                    tappable: true
                    onClicked: root.shown = entry.open ? "" : entry.modelData
                    SettingButton {
                        visible: entry.stopped
                        buttonText: Translation.tr("Resume")
                        enabled: !change.busy
                        onClicked: change.ask(["liminal", "system", "printers", "resume", "--", entry.modelData])
                    }
                    SettingButton {
                        symbol: entry.open ? "expand_less" : "expand_more"
                        tip: entry.open ? Translation.tr("Less") : Translation.tr("Options")
                        onClicked: root.shown = entry.open ? "" : entry.modelData
                    }
                }
                ColumnLayout {
                    visible: entry.open
                    Layout.fillWidth: true
                    Layout.bottomMargin: 10
                    spacing: 0
                    Flow {
                        visible: entry.printer.inks.length > 0
                        Layout.fillWidth: true
                        Layout.leftMargin: 54
                        Layout.rightMargin: 16
                        Layout.bottomMargin: 10
                        spacing: 18
                        Repeater {
                            model: ScriptModel {
                                values: entry.printer.inks
                            }
                            Column {
                                id: ink
                                required property var modelData
                                spacing: 4
                                StyledText {
                                    text: `${ink.modelData.name} · ${ink.modelData.level} %`
                                    textFormat: Text.PlainText
                                    font.pixelSize: Appearance.font.pixelSize.smaller
                                    color: Appearance.colors.colOnSurfaceVariant
                                }
                                Rectangle {
                                    width: 120
                                    height: 6
                                    radius: 3
                                    color: Appearance.colors.colSurfaceContainerHighest
                                    Rectangle {
                                        width: Math.max(height, parent.width * ink.modelData.level / 100)
                                        height: parent.height
                                        radius: 3
                                        color: /^#[0-9a-f]{6}/i.test(ink.modelData.color ?? "") && !/^#0{6}/.test(ink.modelData.color) ? ink.modelData.color.slice(0, 7) : Appearance.colors.colOnSurface
                                    }
                                }
                            }
                        }
                    }
                    SettingChoice {
                        visible: entry.printer.papers.length > 1
                        icon: "description"
                        title: Translation.tr("Paper")
                        value: entry.printer.paper
                        options: entry.printer.papers.map(p => ({ name: p === "Letter" ? Translation.tr("Letter") : p === "Legal" ? Translation.tr("Legal") : p, value: p }))
                        onPicked: value => change.ask(["liminal", "system", "printers", "set", "--", entry.modelData, "paper", value])
                    }
                    SettingSwitch {
                        visible: entry.printer.duplex ?? false
                        icon: "auto_stories"
                        title: Translation.tr("Print on both sides")
                        checked: (entry.printer.sides ?? "").startsWith("two")
                        busy: change.busy || status.busy
                        onChanged: on => change.ask(["liminal", "system", "printers", "set", "--", entry.modelData, "sides", on ? "two-sided-long-edge" : "one-sided"])
                    }
                    Flow {
                        Layout.fillWidth: true
                        Layout.leftMargin: 54
                        Layout.rightMargin: 16
                        Layout.topMargin: 6
                        spacing: 8
                        SettingButton {
                            buttonText: Translation.tr("Print a test page")
                            enabled: !change.busy
                            onClicked: change.ask(["liminal", "system", "printers", "test", "--", entry.modelData])
                        }
                        SettingButton {
                            visible: !(entry.printer.default ?? false)
                            buttonText: Translation.tr("Use by default")
                            enabled: !change.busy
                            onClicked: change.ask(["liminal", "system", "printers", "default", "--", entry.modelData])
                        }
                        SettingButton {
                            danger: true
                            buttonText: Translation.tr("Remove")
                            enabled: !change.busy
                            onClicked: removing.ask(entry.printer)
                        }
                    }
                }
            }
        }
    }

    SettingGroup {
        visible: root.jobs.length > 0
        section: "queue"
        title: Translation.tr("Print queue")
        Repeater {
            model: ScriptModel {
                values: root.jobs.map(j => j.id)
            }
            SettingRow {
                id: jobRow
                required property int modelData
                readonly property var job: root.jobs.find(j => j.id === modelData) ?? { name: "", when: 0 }
                icon: job.state === "printing" ? "print" : job.state === "waiting" ? "hourglass_empty" : "pause"
                title: job.name || Translation.tr("Document")
                readonly property var printer: root.printers.find(p => p.id === job.printer)
                readonly property bool unreachable: (printer?.reasons ?? []).some(r => r.startsWith("offline"))
                subtitle: [job.state === "printing" && !unreachable ? Translation.tr("Printing") : job.state === "waiting" || unreachable ? Translation.tr("Waiting") : Translation.tr("Stopped"),
                    printer?.name ?? "", Qt.locale().toString(new Date(job.when * 1000), "HH:mm")].filter(t => t).join(" · ")
                SettingButton {
                    symbol: "close"
                    tip: Translation.tr("Cancel this document")
                    enabled: !change.busy
                    onClicked: change.ask(["liminal", "system", "printers", "cancel", `${jobRow.modelData}`])
                }
            }
        }
    }

    SettingDialog {
        id: removing
        property var printer: null
        function ask(printer) {
            removing.printer = printer;
            removing.open();
        }
        title: Translation.tr("Remove %1?").arg(removing.printer?.name ?? "")
        description: Translation.tr("What is waiting to be printed on it will be lost")
        acceptText: Translation.tr("Remove")
        danger: true
        onAccepted: {
            removing.close();
            change.ask(["liminal", "system", "printers", "remove", "--", removing.printer.id]);
        }
    }

    SettingDialog {
        id: adding
        dialogWidth: 520
        title: Translation.tr("Add a printer")
        description: adding.byHand ? Translation.tr("The address is in the menu of the printer, in the part about the network") : ""
        property bool byHand: false
        function start() {
            adding.byHand = false;
            adding.error = "";
            address.text = "";
            label.text = "";
            adding.open();
            finder.ask(["liminal", "system", "printers", "find"]);
        }
        function add(uri, name) {
            adding.error = "";
            adder.uri = uri;
            adder.ask(["liminal", "system", "printers", "add", "--name", name, "--", uri]);
        }
        busy: adder.busy
        showAccept: adding.byHand
        acceptText: Translation.tr("Add")
        acceptEnabled: address.text.trim() !== ""
        onAccepted: adding.add(address.text.trim(), label.text.trim() || Translation.tr("Printer"))
        SystemCommand { id: finder }
        SystemCommand {
            id: adder
            property string uri
            onDone: id => {
                adding.close();
                root.shown = `${id}`;
                root.refresh();
            }
            onFailed: error => adding.error = error
        }

        ColumnLayout {
            visible: !adding.byHand
            Layout.fillWidth: true
            spacing: 2
            RowLayout {
                visible: finder.busy
                Layout.fillWidth: true
                Layout.minimumHeight: 56
                spacing: 12
                MaterialLoadingIndicator {
                    loading: visible
                    implicitSize: 28
                }
                StyledText {
                    Layout.fillWidth: true
                    text: Translation.tr("Looking for printers in the network and in the USB ports…")
                    wrapMode: Text.Wrap
                    color: Appearance.colors.colOnSurfaceVariant
                }
            }
            StyledText {
                visible: !finder.busy && (finder.result ?? []).length === 0
                Layout.fillWidth: true
                Layout.topMargin: 8
                Layout.bottomMargin: 8
                wrapMode: Text.Wrap
                text: finder.error || Translation.tr("None has been found. Check that it is turned on and in the same network as this computer.")
                color: Appearance.colors.colOnSurfaceVariant
            }
            Repeater {
                model: finder.busy ? [] : finder.result ?? []
                SettingRow {
                    id: found
                    required property var modelData
                    Layout.leftMargin: -12
                    Layout.rightMargin: -12
                    icon: modelData.usb ? "usb" : "print"
                    title: modelData.name
                    subtitle: modelData.driver ? Translation.tr("It needs the driver of its manufacturer") : [modelData.model === modelData.name ? "" : modelData.model, modelData.place].filter(t => t).join(" · ")
                    SettingButton {
                        visible: !found.modelData.driver
                        enabled: !adder.busy && !found.modelData.added
                        buttonText: found.modelData.added ? Translation.tr("Added") : adder.busy && adder.uri === found.modelData.uri ? Translation.tr("Adding…") : Translation.tr("Add")
                        onClicked: adding.add(found.modelData.uri, found.modelData.name)
                    }
                }
            }
            RowLayout {
                Layout.topMargin: 6
                spacing: 8
                SettingButton {
                    enabled: !finder.busy && !adder.busy
                    symbol: "refresh"
                    buttonText: Translation.tr("Search again")
                    onClicked: finder.ask(["liminal", "system", "printers", "find"])
                }
                SettingButton {
                    enabled: !adder.busy
                    buttonText: Translation.tr("Write its address…")
                    onClicked: {
                        adding.byHand = true;
                        address.focusInput();
                    }
                }
            }
        }
        ColumnLayout {
            visible: adding.byHand
            Layout.fillWidth: true
            spacing: 12
            SettingField {
                id: address
                label: Translation.tr("Address, such as 192.168.1.50")
                enabled: !adder.busy
                onAccepted: adding.submit()
            }
            SettingField {
                id: label
                label: Translation.tr("Name")
                placeholder: Translation.tr("Printer")
                enabled: !adder.busy
                onAccepted: adding.submit()
            }
        }
    }
}
