pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/**
 * Chooses the program that opens some files.
 */
FilesDialog {
    id: root
    required property var programs // Answer of the engine: { best, all, mime, type }
    required property string about
    property string note: ""
    signal accepted(string app)
    property string chosen: programs.best[0]?.id ?? ""
    wide: 440
    title: Translation.tr("Open with")
    text: (note !== "" ? note : programs.best.length > 0 ? about : Translation.tr("No program opens “%1”.").arg(about)) + (missing ? " " + Translation.tr("You need %1, which is not installed.").arg(missing.name) : "")

    /** What usually opens these files, when there is nothing for them. */
    readonly property var missing: programs.best.length > 0 ? null
        : /officedocument|opendocument|msword|ms-excel|ms-powerpoint|rtf/.test(programs.mime ?? "") ? { name: "LibreOffice", package: "libreoffice-fresh" }
        : /epub|mobipocket/.test(programs.mime ?? "") ? { name: "Foliate", package: "foliate" }
        : /bittorrent/.test(programs.mime ?? "") ? { name: "qBittorrent", package: "qbittorrent" } : null

    readonly property var shown: {
        const plain = t => t.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
        const wanted = plain(search.text.trim());
        const best = programs.best.map(p => p.id);
        const list = [...programs.best.map(p => Object.assign({ best: true }, p)), ...programs.all.filter(p => !best.includes(p.id))];
        return wanted === "" ? list : list.filter(p => plain(p.name).includes(wanted));
    }
    // With nothing recommended, the first of the list has no reason to be the good one.
    onShownChanged: if (!shown.some(p => p.id === chosen)) chosen = programs.best.length > 0 || search.text.trim() !== "" ? shown[0]?.id ?? "" : ""

    FilesField {
        id: search
        focus: true
        Layout.fillWidth: true
        placeholderText: Translation.tr("Search programs")
        onAccepted: root.accept()
        Keys.onPressed: event => {
            const step = event.key === Qt.Key_Down ? 1 : event.key === Qt.Key_Up ? -1 : 0;
            if (step === 0 || root.shown.length === 0) return;
            const i = Math.max(0, Math.min(root.shown.length - 1, root.shown.findIndex(p => p.id === root.chosen) + step));
            root.chosen = root.shown[i].id;
            list.positionViewAtIndex(i, ListView.Contain);
            event.accepted = true;
        }
    }
    ListView {
        id: list
        Layout.fillWidth: true
        Layout.fillHeight: true
        implicitHeight: 300
        clip: true
        spacing: 2
        model: root.shown
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: StyledScrollBar {}
        section.property: "modelData.best"
        delegate: RippleButton {
            id: program
            Accessible.name: modelData.name
            required property var modelData
            width: ListView.view.width
            implicitHeight: 44
            buttonRadius: Appearance.rounding.small
            pointingHandCursor: false
            focusPolicy: Qt.NoFocus
            toggled: root.chosen === modelData.id
            colBackgroundToggled: Appearance.colors.colSecondaryContainer
            colBackgroundToggledHover: Appearance.colors.colSecondaryContainerHover
            colRippleToggled: Appearance.colors.colSecondaryContainerActive
            colBackgroundHover: Appearance.colors.colLayer3Hover
            downAction: () => root.chosen = modelData.id
            onDoubleClicked: root.accept()
            contentItem: RowLayout {
                spacing: 12
                Image {
                    Layout.leftMargin: 6
                    Layout.preferredWidth: 28
                    Layout.preferredHeight: 28
                    asynchronous: true
                    sourceSize: Qt.size(56, 56)
                    source: Quickshell.iconPath(program.modelData.icon || "application-x-executable", "application-x-executable")
                }
                StyledText {
                    Layout.fillWidth: true
                    text: program.modelData.name
                    textFormat: Text.PlainText
                    elide: Text.ElideRight
                    color: program.toggled ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colOnSurface
                }
                StyledText {
                    Layout.rightMargin: 10
                    visible: program.modelData.best ?? false
                    text: program.modelData.id === root.programs.best[0]?.id ? Translation.tr("Default program") : Translation.tr("Recommended")
                    font.pixelSize: Appearance.font.pixelSize.smaller
                    color: program.toggled ? Appearance.colors.colOnSecondaryContainer : Appearance.colors.colSubtext
                }
            }
        }
        StyledText {
            anchors.centerIn: parent
            visible: root.shown.length === 0
            text: Translation.tr("No program has that name")
            color: Appearance.colors.colSubtext
        }
    }
    FilesCheck {
        id: always
        visible: (root.programs.mime ?? "") !== ""
        Layout.fillWidth: true
        text: Translation.tr("Always use it for “%1”").arg(root.programs.type)
    }

    function accept() {
        if (root.chosen === "") return;
        if (always.checked) FilesEngine.ask({ do: "set-default", mime: root.programs.mime, app: root.chosen });
        root.accepted(root.chosen);
        root.close();
    }
    buttons: [
        FilesDialogButton {
            visible: root.missing !== null
            main: true
            buttonText: Translation.tr("Get %1").arg(root.missing?.name ?? "")
            onClicked: {
                Quickshell.execDetached(["liminal", "apps", "open", "package/" + root.missing.package]);
                root.close();
            }
        },
        FilesDialogButton {
            main: root.missing === null
            enabled: root.chosen !== ""
            buttonText: Translation.tr("Open")
            onClicked: root.accept()
        },
        FilesDialogButton {
            buttonText: Translation.tr("Cancel")
            onClicked: root.close()
        }
    ]
}
