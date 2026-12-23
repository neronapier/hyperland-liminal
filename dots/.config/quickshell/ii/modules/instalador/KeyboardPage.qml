import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

ColumnLayout {
    id: root

    readonly property bool canNext: true
    readonly property string hint: Setup.latin ? "" : Translation.tr("It starts with Latin letters; Alt + Shift switches to this layout and back.")

    function focusFirst() {
        layouts.focusList();
    }
    Component.onCompleted: Setup.chooseLayout(Setup.layout, Setup.variant)

    spacing: 12

    KeyboardView {
        Layout.alignment: Qt.AlignHCenter
        Layout.preferredWidth: 680
        keys: Setup.keys
        iso: Setup.model !== "pc104" && Setup.layout !== "us"
    }
    RowLayout {
        spacing: 12
        StyledText {
            text: Translation.tr("Keyboard model:")
            color: Appearance.colors.colOnSurface
        }
        Choice {
            Layout.fillWidth: true
            options: Setup.info?.models ?? []
            value: Setup.model
            onChosen: key => Setup.model = key
        }
    }
    RowLayout {
        Layout.fillHeight: true
        spacing: 12
        PickList {
            id: layouts
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredWidth: 1
            label: Translation.tr("Layout")
            options: Setup.info?.layouts ?? []
            value: Setup.layout
            onChosen: key => Setup.chooseLayout(key)
        }
        PickList {
            Layout.fillWidth: true
            Layout.fillHeight: true
            Layout.preferredWidth: 1
            label: Translation.tr("Variant")
            options: [{ key: "", name: Translation.tr("Default") }, ...(Setup.layoutInfo?.variants ?? [])]
            value: Setup.variant
            onChosen: key => Setup.chooseLayout(Setup.layout, key)
        }
    }
    Field {
        Layout.fillWidth: true
        placeholderText: Translation.tr("Type here to try the keyboard")
    }
}
