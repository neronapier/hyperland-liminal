pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * Asks everything about some files and shows it in a table.
 */
ColumnLayout {
    id: root
    required property var rows
    property bool full: false // With what only matters in the properties
    property var info: ({})
    property var more: ({})
    property var sum: null
    property int asked: 0
    property int measuring: 0
    readonly property var one: rows.length === 1 ? rows[0] : null
    readonly property string key: rows.map(r => r.u + r.t + r.s).join("\n")
    spacing: 8

    onKeyChanged: later.restart()
    Component.onCompleted: load()
    Timer { // Going through a folder with the arrows doesn't ask about each file
        id: later
        interval: 90
        onTriggered: root.load()
    }

    function stop() {
        if (root.measuring > 0) FilesEngine.send({ do: "stop-measuring", measure: root.measuring });
        root.measuring = 0;
    }
    Component.onDestruction: stop()

    function load() {
        root.info = {};
        root.more = {};
        root.sum = null;
        root.stop();
        root.asked = 0;
        if (rows.length === 0) return;
        const uris = rows.map(r => r.u);
        const id = FilesEngine.ask({ do: "info", uris: uris }, r => {
            if (root.asked !== id || r.error) return;
            root.info = r;
            if (rows.length > 1 || r.d) root.measuring = FilesEngine.ask({ do: "measure", uris: uris }, null);
            if (rows.length === 1 && !r.d) FilesEngine.ask({ do: "more", uri: uris[0] }, m => {
                if (root.asked === id) root.more = m;
            });
        });
        root.asked = id;
    }

    Connections {
        target: FilesEngine
        function onMeasured(data) {
            if (data.id === root.measuring) root.sum = data;
        }
    }

    readonly property var table: {
        const t = [], i = info, add = (name, value) => { if (value !== undefined && value !== null && value !== "") t.push([name, value]); };
        const folder = one?.d ?? false;
        if (rows.length > 1 || folder) {
            const s = sum;
            add(Translation.tr("Size"), s ? FilesEngine.size(s.bytes) + (s.done ? "" : "…") : "…");
            if (s) add(Translation.tr("Contents"), s.done && s.files + s.dirs === 0 ? Translation.tr("Empty") : [s.files === 1 ? Translation.tr("1 file") : Translation.tr("%1 files").arg(s.files.toLocaleString(Qt.locale(), "f", 0)),
                s.dirs === 0 ? "" : s.dirs === 1 ? Translation.tr("1 folder") : Translation.tr("%1 folders").arg(s.dirs.toLocaleString(Qt.locale(), "f", 0))].filter(x => x).join(", "));
        } else if (one) {
            add(Translation.tr("Size"), full && one.s >= 1000 ? Translation.tr("%1 (%2 bytes)").arg(FilesEngine.size(one.s)).arg(one.s.toLocaleString(Qt.locale(), "f", 0)) : FilesEngine.size(one.s));
        }
        if (!one) return t;
        const w = i.width ?? more.width, h = i.height ?? more.height;
        if (w && h) add(Translation.tr("Dimensions"), `${w} × ${h}`);
        if (more.duration) add(Translation.tr("Duration"), FilesEngine.duration(more.duration));
        add(Translation.tr("Title"), more.title);
        add(Translation.tr("Artist"), more.artist);
        add(Translation.tr("Album"), more.album);
        add(Translation.tr("Location"), i.folder === "~" ? Translation.tr("Home") : i.folder);
        add(Translation.tr("Leads to"), i.target);
        add(Translation.tr("Modified"), (i.t ?? one.t) ? FilesEngine.date(i.t ?? one.t, true) : "");
        if (full && i.born) add(Translation.tr("Created"), FilesEngine.date(i.born, true));
        if (full && i.seen) add(Translation.tr("Last opened"), FilesEngine.date(i.seen, true));
        if (one.dt) add(Translation.tr("Deleted"), FilesEngine.date(new Date(one.dt).getTime() / 1000, true));
        if (i.total) add(Translation.tr("Free space"), Translation.tr("%1 of %2").arg(FilesEngine.size(i.free)).arg(FilesEngine.size(i.total)));
        if (full) add(Translation.tr("Type"), i.m);
        return t;
    }

    Repeater {
        model: root.table
        RowLayout {
            id: line
            required property var modelData
            Layout.fillWidth: true
            spacing: 12
            StyledText {
                Layout.preferredWidth: 96
                Layout.alignment: Qt.AlignTop
                text: line.modelData[0]
                font.pixelSize: Appearance.font.pixelSize.smallie
                font.family: Appearance.font.family.main
                color: Appearance.colors.colSubtext
            }
            StyledText {
                Layout.fillWidth: true
                text: line.modelData[1]
                textFormat: Text.PlainText
                wrapMode: Text.WrapAtWordBoundaryOrAnywhere
                maximumLineCount: 4
                elide: Text.ElideRight
                font.pixelSize: Appearance.font.pixelSize.smallie
                font.family: Appearance.font.family.main
                color: Appearance.colors.colOnSurface
            }
        }
    }
}
