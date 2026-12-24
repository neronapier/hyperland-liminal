import QtQuick
import qs.services

/** The fonts of the system. `pick` says which one is in use and what to do with the new one. */
SettingPicker {
    id: root
    property var then: null
    function pick(title: string, current: string, then: var) {
        root.title = title;
        root.value = current;
        root.then = then;
        root.open();
    }
    searchHint: Translation.tr("Name of the font")
    items: root.visible ? Qt.fontFamilies().filter(f => !f.startsWith(".")).map(f => ({ name: f, value: f })) : []
    onPicked: value => {
        if (value !== root.value) root.then(value);
    }
}
