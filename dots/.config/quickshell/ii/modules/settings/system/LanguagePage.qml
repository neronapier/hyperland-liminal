pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Language and region")
    loading: !status.loaded && status.error.length === 0
    errorSource: change
    error: status.error
    onErrorClosed: change.error = status.error = ""
    readonly property var info: status.result ?? ({ available: [] })

    /** "español (Perú)"; the codes that Qt does not know keep their name. */
    function nameOf(id: string): string {
        const code = id.split(/[.@]/)[0];
        const l = Qt.locale(code);
        const extra = id.includes("@") ? ` · ${id.split("@")[1]}` : "";
        if (code === "C" || l.name === "C" || l.name.split("_")[0] !== code.split("_")[0]) return id;
        const name = l.nativeLanguageName.replace(/\s*\(.*\)$/, "").split(/ de | of /)[0];
        const clean = name.charAt(0).toUpperCase() + name.slice(1);
        const place = l.name === code ? l.nativeTerritoryName : code.split("_")[1];
        return `${clean} (${place})${extra}`;
    }
    readonly property var choices: {
        const all = root.info.available.filter(a => !a.id.startsWith("C")).map(a => ({ value: a.id, name: root.nameOf(a.id), detail: a.id.split(".")[0], search: a.words }));
        // Those without a name in Qt go last: few people look for them by their code.
        const unnamed = a => a.name === a.value ? 1 : 0;
        return all.sort((a, b) => unnamed(a) - unnamed(b) || a.name.localeCompare(b.name));
    }
    readonly property var sample: Qt.locale((root.info.formats ?? "C").split(/[.@]/)[0])
    function change_(language: string, formats: string) {
        change.ask(["liminal", "system", "locale", "set", language, "--formats", formats]);
    }

    SystemCommand {
        id: status
        Component.onCompleted: ask(["liminal", "system", "locale"])
    }
    SystemCommand {
        id: change
        onDone: status.ask(["liminal", "system", "locale"])
        onFailed: status.ask(["liminal", "system", "locale"])
    }

    SettingNotice {
        visible: change.busy
        icon: "hourglass_top"
        text: Translation.tr("Preparing the language. It can take a minute.")
    }
    SettingNotice {
        visible: !change.busy && change.loaded
        icon: "logout"
        text: Translation.tr("Log out and in again to see the change everywhere")
        SettingButton {
            buttonText: Translation.tr("Log out…")
            onClicked: closing.open()
        }
    }

    SettingNotice {
        visible: Translation.automatic
        icon: "translate"
        text: Translation.tr("The texts in this language are an automatic translation that no native speaker has reviewed yet. Some may sound odd.")
    }

    SettingGroup {
        section: "language"
        SettingRow {
            icon: "translate"
            title: Translation.tr("Language")
            subtitle: root.nameOf(root.info.language ?? "C")
            clickable: !change.busy
            onClicked: picker.pick(Translation.tr("Language"), root.info.language, value => root.change_(value, root.info.formats === root.info.language ? value : root.info.formats))
        }
        SettingRow {
            icon: "public"
            title: Translation.tr("Formats")
            subtitle: root.nameOf(root.info.formats ?? "C")
            clickable: !change.busy
            onClicked: picker.pick(Translation.tr("Formats"), root.info.formats, value => root.change_(root.info.language, value))
        }
    }

    SettingGroup {
        title: Translation.tr("This is how they look")
        Repeater {
            model: [
                { icon: "event", name: Translation.tr("Date"), text: root.sample.toString(new Date(2026, 11, 24, 15, 30), Locale.ShortFormat) },
                { icon: "calendar_today", name: Translation.tr("Long date"), text: new Date(2026, 11, 24).toLocaleDateString(root.sample, Locale.LongFormat) },
                { icon: "123", name: Translation.tr("Number"), text: Number(1234567.89).toLocaleString(root.sample, "f", 2) },
                { icon: "payments", name: Translation.tr("Currency"), text: Number(1299.5).toLocaleCurrencyString(root.sample) }
            ]
            SettingRow {
                required property var modelData
                icon: modelData.icon
                title: modelData.name
                StyledText {
                    text: modelData.text
                    color: Appearance.colors.colOnSurfaceVariant
                }
            }
        }
    }

    SettingPicker {
        id: picker
        property var then: null
        function pick(title, current, then) {
            picker.title = title;
            picker.value = current;
            picker.then = then;
            picker.open();
        }
        searchHint: Translation.tr("Language or country")
        items: root.choices
        onPicked: value => {
            if (value !== picker.value) picker.then(value);
        }
    }
    SettingDialog {
        id: closing
        title: Translation.tr("Log out now?")
        description: Translation.tr("Open applications will be closed: save your work first")
        acceptText: Translation.tr("Log out")
        onAccepted: Session.logout()
    }
}
