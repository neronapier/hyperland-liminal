pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Applications")
    loading: !status.loaded && status.error.length === 0
    errorSource: change
    error: status.error
    onErrorClosed: change.error = status.error = ""

    readonly property var kinds: ({
        browser: { icon: "language", name: Translation.tr("Web browser") },
        mail: { icon: "mail", name: Translation.tr("Email") },
        files: { icon: "folder", name: Translation.tr("Files") },
        images: { icon: "image", name: Translation.tr("Images") },
        video: { icon: "movie", name: Translation.tr("Video") },
        music: { icon: "music_note", name: Translation.tr("Music") },
        pdf: { icon: "picture_as_pdf", name: Translation.tr("PDF documents") },
        text: { icon: "description", name: Translation.tr("Text") },
        terminal: { icon: "terminal", name: Translation.tr("Terminal") }
    })
    function refresh() {
        status.ask(["liminal", "system", "apps"]);
        startup.ask(["liminal", "system", "startup"]);
    }
    Component.onCompleted: refresh()
    SystemCommand { id: status }
    SystemCommand { id: startup }
    SystemCommand {
        id: change
        onDone: root.refresh()
        onFailed: root.refresh()
    }

    SettingGroup {
        section: "programs"
        title: Translation.tr("Programs")
        Repeater {
            model: [
                { page: "explore", icon: "apps", name: Translation.tr("Install and remove programs"), text: Translation.tr("Search, see what each one is and what it takes") },
                { page: "updates", icon: "upgrade", name: Translation.tr("Updates"), text: Translation.tr("Of the system and of all the programs") },
                { page: "copies", icon: "history", name: Translation.tr("System copies"), text: Translation.tr("To go back if something goes wrong") }
            ]
            SettingRow {
                required property var modelData
                icon: modelData.icon
                title: modelData.name
                subtitle: modelData.text
                clickable: true
                onClicked: Quickshell.execDetached(["liminal", "apps", "open", modelData.page])
            }
        }
    }

    SettingGroup {
        section: "defaults"
        title: Translation.tr("Default applications")
        description: Translation.tr("The ones that open files and links")
        Repeater {
            model: ScriptModel { values: status.result ?? []; objectProp: "kind" }
            SettingChoice {
                id: kind
                required property var modelData
                icon: root.kinds[modelData.kind].icon
                title: root.kinds[modelData.kind].name
                subtitle: modelData.options.length === 0 ? Translation.tr("No application installed for this") : ""
                enabled: modelData.options.length > 0
                value: modelData.current ?? ""
                options: modelData.options.map(o => ({ value: o.id, name: o.name }))
                onPicked: value => change.ask(["liminal", "system", "apps", "default", kind.modelData.kind, value])
            }
        }
    }

    SettingGroup {
        section: "startup"
        title: Translation.tr("Applications at startup")
        description: Translation.tr("They open on their own when you enter")
        actions: SettingButton {
            symbol: "add"
            buttonText: Translation.tr("Add")
            enabled: startup.loaded
            onClicked: picker.open()
        }
        StyledText {
            visible: (startup.result?.entries ?? []).length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("No application opens at the start")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel { values: startup.result?.entries ?? []; objectProp: "id" }
            SettingRow {
                id: entry
                required property var modelData
                leading: AppIcon {
                    implicitSize: 28
                    source: entry.modelData.icon
                }
                title: modelData.name
                subtitle: modelData.installed ? "" : Translation.tr("It is no longer installed")
                SettingButton {
                    symbol: "delete"
                    tip: Translation.tr("Remove %1").arg(entry.modelData.name)
                    onClicked: change.ask(["liminal", "system", "startup", "remove", entry.modelData.id])
                }
                StyledSwitch {
                    checked: entry.modelData.on
                    activeFocusOnTab: true
                    Accessible.name: entry.modelData.name
                    onToggled: change.ask(["liminal", "system", "startup", "set", entry.modelData.id, checked ? "on" : "off"])
                }
            }
        }
    }

    SettingGroup {
        id: card
        section: "card"
        visible: NvidiaCard.available
        readonly property var entries: NvidiaCard.programs.map(id => DesktopEntries.byId(id)).filter(e => e)
        title: Translation.tr("NVIDIA card")
        description: Translation.tr("These applications always use it. The others use the card of the screen, which saves battery.")
        actions: SettingButton {
            symbol: "add"
            buttonText: Translation.tr("Add")
            enabled: !NvidiaCard.busy
            onClicked: cardPicker.open()
        }
        SettingNotice { text: NvidiaCard.error }
        StyledText {
            visible: card.entries.length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("No application always uses it")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel { values: card.entries }
            SettingRow {
                id: user
                required property var modelData
                leading: AppIcon {
                    implicitSize: 28
                    source: user.modelData.icon
                }
                title: modelData.name
                SettingButton {
                    symbol: "delete"
                    tip: Translation.tr("Remove %1").arg(user.modelData.name)
                    enabled: !NvidiaCard.busy
                    onClicked: NvidiaCard.set(user.modelData.id, false)
                }
            }
        }
    }

    SettingPicker {
        id: cardPicker
        title: Translation.tr("Always use the NVIDIA card")
        searchHint: Translation.tr("Search applications")
        items: DesktopEntries.applications.values.filter(e => !e.noDisplay && !NvidiaCard.always(e.id)).map(e => ({ name: e.name, icon: e.icon, value: e.id })).sort((a, b) => a.name.localeCompare(b.name))
        onPicked: value => NvidiaCard.set(value, true)
    }

    SettingPicker {
        id: picker
        title: Translation.tr("Open at startup")
        searchHint: Translation.tr("Search applications")
        items: (startup.result?.available ?? []).map(a => ({ name: a.name, icon: a.icon, value: a.id }))
        onPicked: value => change.ask(["liminal", "system", "startup", "add", value])
    }
}
