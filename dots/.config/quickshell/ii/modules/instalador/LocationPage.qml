import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

ColumnLayout {
    id: root

    readonly property bool canNext: true
    readonly property var zones: Setup.info?.zones ?? []
    readonly property string region: Setup.zone.includes("/") ? Setup.zone.split("/")[0] : "UTC"
    readonly property var regionNames: ({
        Africa: Translation.tr("Africa"), America: Translation.tr("America"), Antarctica: Translation.tr("Antarctica"),
        Arctic: Translation.tr("Arctic"), Asia: Translation.tr("Asia"), Atlantic: Translation.tr("Atlantic"),
        Australia: Translation.tr("Australia"), Europe: Translation.tr("Europe"), Indian: Translation.tr("Indian Ocean"),
        Pacific: Translation.tr("Pacific"), UTC: "UTC"
    })
    function split(key) {
        return key.includes("/") ? key.split("/")[0] : "UTC";
    }

    function focusFirst() {
        regionChoice.forceActiveFocus();
    }

    spacing: 0

    Item {
        id: room
        Layout.fillWidth: true
        Layout.fillHeight: true
        WorldMap {
            anchors.centerIn: parent
            width: Math.min(room.width, room.height / 0.392)
            height: width * 0.392
            zones: root.zones.filter(z => z.lat !== undefined && z.key !== "UTC")
            zone: Setup.zoneInfo
            onChosen: key => Setup.chooseZone(key)
        }
    }

    RowLayout {
        Layout.topMargin: 16
        spacing: 12
        StyledText {
            text: Translation.tr("Region:")
            color: Appearance.colors.colOnSurface
        }
        Choice {
            id: regionChoice
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            Accessible.name: current?.name ?? Translation.tr("Region:")
            options: [...new Set(root.zones.map(z => root.split(z.key)))].map(r => ({ key: r, name: root.regionNames[r] ?? r })).sort((a, b) => a.name.localeCompare(b.name))
            value: root.region
            onChosen: key => {
                if (key !== root.region)
                    Setup.chooseZone(root.zones.find(z => root.split(z.key) === key).key);
            }
        }
        StyledText {
            Layout.leftMargin: 12
            text: Translation.tr("Time zone:")
            color: Appearance.colors.colOnSurface
        }
        Choice {
            Layout.fillWidth: true
            Layout.preferredWidth: 1
            Accessible.name: current?.name ?? Translation.tr("Time zone:")
            options: root.zones.filter(z => root.split(z.key) === root.region).map(z => ({ key: z.key, name: Setup.cityName(z.key) })).sort((a, b) => a.name.localeCompare(b.name))
            value: Setup.zone
            onChosen: key => Setup.chooseZone(key)
        }
    }

    component Line: RowLayout {
        id: line
        property string text: ""
        signal change
        spacing: 12
        StyledText {
            Layout.fillWidth: true
            text: line.text
            color: Appearance.colors.colOnSurface
            wrapMode: Text.Wrap
        }
        ActionButton {
            implicitHeight: 36
            buttonText: Translation.tr("Change…")
            onClicked: line.change()
        }
    }
    Line {
        Layout.topMargin: 14
        text: Translation.tr("The system language will be %1.").arg(Setup.localeName(Setup.locale))
        onChange: dialog.ask("locale", Translation.tr("System language"), Setup.locale)
    }
    Line {
        Layout.topMargin: 6
        text: Translation.tr("Numbers and dates will be written as in %1.").arg(Setup.localeName(Setup.formats)) + "  " + dialog.example(Setup.formats)
        onChange: dialog.ask("formats", Translation.tr("Numbers and dates"), Setup.formats)
    }

    SetupDialog {
        id: dialog
        property string what: ""
        property string value: ""
        function ask(what, title, value) {
            dialog.what = what;
            dialog.title = title;
            dialog.value = value;
            dialog.open();
        }
        function example(key) {
            const l = Qt.locale(key.split(".")[0]);
            return `${(1234567.89).toLocaleString(l, "f", 2)}  ·  ${new Date().toLocaleDateString(l, Locale.ShortFormat)}`;
        }
        width: 480
        icon: what === "locale" ? "translate" : "calendar_month"
        onAccepted: {
            Setup.localeChosen = true;
            Setup[what] = value;
        }
        onOpened: list.focusList()

        PickList {
            id: list
            Layout.fillWidth: true
            Layout.preferredHeight: 300
            label: dialog.title
            options: Setup.localeNames
            value: dialog.value
            onChosen: key => dialog.value = key
        }
        StyledText {
            Layout.fillWidth: true
            text: dialog.example(dialog.value)
            color: Appearance.colors.colOnSurfaceVariant
        }
    }
}
