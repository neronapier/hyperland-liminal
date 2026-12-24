pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * Changes the name of several files at once, showing how they will end up.
 */
FilesDialog {
    id: root
    required property var rows
    signal accepted(var pairs)
    property bool numbering: true
    wide: 520
    title: Translation.tr("Rename %1").arg(FilesEngine.count(rows.length))

    function split(row) {
        const dot = row.d ? -1 : row.n.search(/\.(tar\.)?[^.]{1,10}$/i);
        return dot > 0 ? [row.n.slice(0, dot), row.n.slice(dot)] : [row.n, ""];
    }

    readonly property var names: rows.map((r, i) => {
        const [stem, ext] = split(r);
        if (!numbering) return find.text === "" ? r.n : stem.split(find.text).join(change.text) + ext;
        const base = pattern.text, n = i + (parseInt(start.text) || 0);
        const hashes = base.match(/#+/);
        if (hashes) return base.replace(/#+/, String(n).padStart(hashes[0].length, "0")) + ext;
        return `${base} ${n}${ext}`;
    })
    readonly property string problem: {
        const seen = Object.create(null);
        for (const n of names) {
            if (n === "" || n.startsWith(".") && n.length < 2) return Translation.tr("There are empty names");
            if (n.includes("/")) return Translation.tr("Names can't have “/”");
            if (seen[n]) return Translation.tr("Two files would be called “%1”").arg(n);
            seen[n] = true;
        }
        return "";
    }
    readonly property bool changes: names.some((n, i) => n !== rows[i].n)

    Row {
        spacing: 2
        SelectionGroupButton {
            leftmost: true
            buttonText: Translation.tr("Name and number")
            toggled: root.numbering
            onClicked: root.numbering = true
        }
        SelectionGroupButton {
            rightmost: true
            buttonText: Translation.tr("Replace text")
            toggled: !root.numbering
            onClicked: root.numbering = false
        }
    }
    RowLayout {
        visible: root.numbering
        spacing: 8
        FilesField {
            id: pattern
            focus: true
            Layout.fillWidth: true
            text: Translation.tr("File ##")
            placeholderText: Translation.tr("Name")
            Component.onCompleted: selectAll()
            onAccepted: root.accept()
        }
        StyledText {
            text: Translation.tr("from")
            color: Appearance.colors.colOnSurfaceVariant
        }
        FilesField {
            id: start
            Layout.preferredWidth: 70
            text: "1"
            horizontalAlignment: TextInput.AlignHCenter
            validator: IntValidator { bottom: 0; top: 999999 }
            onAccepted: root.accept()
        }
    }
    RowLayout {
        visible: !root.numbering
        spacing: 8
        FilesField {
            id: find
            Layout.fillWidth: true
            placeholderText: Translation.tr("Text to find")
            onAccepted: root.accept()
        }
        MaterialSymbol {
            text: Translation.rightToLeft ? "arrow_back" : "arrow_forward"
            iconSize: 20
            color: Appearance.colors.colOnSurfaceVariant
        }
        FilesField {
            id: change
            Layout.fillWidth: true
            placeholderText: Translation.tr("New text")
            onAccepted: root.accept()
        }
    }
    StyledText {
        visible: root.numbering
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        text: Translation.tr("Each # is a digit of the number. The extension stays the same.")
        font.pixelSize: Appearance.font.pixelSize.smallie
        color: Appearance.colors.colOnSurfaceVariant
    }
    Rectangle {
        Layout.fillWidth: true
        Layout.fillHeight: true
        implicitHeight: Math.min(220, root.rows.length * 30 + 16)
        radius: Appearance.rounding.normal
        color: Appearance.m3colors.m3surfaceContainerHighest
        ListView {
            anchors.fill: parent
            anchors.margins: 8
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            ScrollBar.vertical: StyledScrollBar {}
            model: root.rows.length
            delegate: RowLayout {
                id: line
                required property int index
                width: ListView.view.width
                height: 30
                spacing: 10
                StyledText {
                    Layout.leftMargin: 6
                    Layout.fillWidth: true
                    Layout.preferredWidth: 1
                    text: root.rows[line.index].n
                    textFormat: Text.PlainText
                    elide: Text.ElideMiddle
                    font.family: Appearance.font.family.main
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    color: Appearance.colors.colOnSurfaceVariant
                }
                MaterialSymbol {
                    text: Translation.rightToLeft ? "arrow_back" : "arrow_forward"
                    iconSize: 16
                    color: Appearance.colors.colOnSurfaceVariant
                }
                StyledText {
                    Layout.rightMargin: 10
                    Layout.fillWidth: true
                    Layout.preferredWidth: 1
                    text: root.names[line.index] ?? ""
                    textFormat: Text.PlainText
                    elide: Text.ElideMiddle
                    font.family: Appearance.font.family.main
                    font.pixelSize: Appearance.font.pixelSize.smallie
                    color: Appearance.colors.colOnSurface
                }
            }
        }
    }
    StyledText {
        visible: root.problem !== ""
        Layout.fillWidth: true
        wrapMode: Text.Wrap
        textFormat: Text.PlainText
        text: root.problem
        color: Appearance.colors.colError
    }

    function accept() {
        if (problem !== "" || !changes) return;
        root.accepted(rows.map((r, i) => ({ u: r.u, n: names[i] })));
        root.close();
    }
    buttons: [
        FilesDialogButton {
            main: true
            enabled: root.problem === "" && root.changes
            buttonText: Translation.tr("Rename")
            onClicked: root.accept()
        },
        FilesDialogButton {
            buttonText: Translation.tr("Cancel")
            onClicked: root.close()
        }
    ]
}
