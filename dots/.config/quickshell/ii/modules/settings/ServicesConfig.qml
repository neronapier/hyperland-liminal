import QtQuick
import QtQuick.Controls
import QtQuick.Dialogs
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Services")

    function short(path: string): string {
        const home = Directories.home.replace(/^file:\/\//, "");
        return path === home || path.startsWith(home + "/") ? path.replace(home, "~") : path;
    }

    SettingGroup {
        section: "assistant"
        title: Translation.tr("Artificial intelligence")
        SettingChoice {
            icon: "neurology"
            title: Translation.tr("Assistant in the left panel")
            subtitle: Translation.tr("With «Only in this computer», nothing you write leaves it")
            value: Config.options.policies.ai
            options: [
                { value: 0, name: Translation.tr("Off") },
                { value: 1, name: Translation.tr("On") },
                { value: 2, name: Translation.tr("Only in this computer") }
            ]
            onPicked: value => Config.options.policies.ai = value
        }
        SettingRow {
            enabled: Config.options.policies.ai !== 0
            icon: "edit_note"
            title: Translation.tr("Instructions for the assistant")
            subtitle: Translation.tr("How it has to answer. They go with every question.")
            clickable: enabled
            onClicked: {
                prompt.text = Config.options.ai.systemPrompt;
                instructions.open();
            }
        }
    }

    SettingGroup {
        section: "search"
        title: Translation.tr("Search")
        SettingSwitch {
            icon: "draft"
            title: Translation.tr("Find files in the launcher")
            subtitle: Translation.tr("By their name, in your home folder. Hidden files and those that programs generate are left out")
            checked: Config.options.search.files
            onChanged: on => Config.options.search.files = on
        }
        SettingChoice {
            id: engine
            readonly property string address: Config.options.search.engineBaseUrl
            readonly property var known: [
                { value: "https://www.google.com/search?q=", name: "Google" },
                { value: "https://duckduckgo.com/?q=", name: "DuckDuckGo" },
                { value: "https://www.bing.com/search?q=", name: "Bing" },
                { value: "https://search.brave.com/search?q=", name: "Brave" },
                { value: "https://www.startpage.com/do/search?q=", name: "Startpage" },
                { value: "https://www.ecosia.org/search?q=", name: "Ecosia" }
            ]
            property bool other: !known.some(e => e.value === address)
            icon: "travel_explore"
            title: Translation.tr("Search engine")
            value: other ? "" : address
            options: [...known, { value: "", name: Translation.tr("Another one") }]
            onPicked: value => {
                engine.other = value.length === 0;
                if (value.length > 0) Config.options.search.engineBaseUrl = value;
            }
        }
        SettingText {
            visible: engine.other
            wide: true
            needed: true
            icon: "link"
            title: Translation.tr("Address of the search engine")
            subtitle: Translation.tr("Up to where the words that are searched for go")
            placeholder: "https://…/search?q="
            value: engine.address
            onEdited: text => Config.options.search.engineBaseUrl = text.trim()
        }
    }

    SettingGroup {
        id: weather
        readonly property var options: Config.options.bar.weather
        section: "weather"
        title: Translation.tr("Weather")
        description: Translation.tr("It is shown from Bar and from Desktop")
        SettingSwitch {
            icon: "my_location"
            title: Translation.tr("Where the computer is")
            subtitle: Translation.tr("If it can't be known, the city is used")
            checked: weather.options.enableGPS
            onChanged: on => weather.options.enableGPS = on
        }
        SettingText {
            icon: "location_city"
            title: Translation.tr("City name")
            subtitle: Translation.tr("Empty, the one of your internet connection")
            placeholder: "Arequipa"
            value: weather.options.city
            onEdited: text => weather.options.city = text
        }
        SettingChoice {
            icon: "thermometer"
            title: Translation.tr("Units")
            choiceWidth: 260
            value: weather.options.useUSCS
            options: [
                { value: false, name: Translation.tr("Celsius and kilometers") },
                { value: true, name: Translation.tr("Fahrenheit and miles") }
            ]
            onPicked: value => weather.options.useUSCS = value
        }
        SettingSlider {
            icon: "update"
            title: Translation.tr("How often it is checked")
            from: 5
            to: 60
            stepSize: 5
            format: v => `${Math.round(v)} min`
            value: weather.options.fetchInterval
            onPicked: v => weather.options.fetchInterval = Math.round(v)
        }
    }

    SettingGroup {
        section: "saving"
        title: Translation.tr("Recordings and screenshots")
        SettingRow {
            icon: "video_library"
            title: Translation.tr("Screen recordings")
            subtitle: root.short(Config.options.screenRecord.savePath)
            SettingButton {
                buttonText: Translation.tr("Change…")
                Accessible.name: Translation.tr("Change the folder of the recordings")
                onClicked: folder.pick(Config.options.screenRecord.savePath, path => Config.options.screenRecord.savePath = path)
            }
        }
        SettingSwitch {
            icon: "mic"
            title: Translation.tr("Record the microphone with the screen")
            subtitle: Translation.tr("In every recording of the screen, with or without the sound of the computer")
            checked: Config.options.screenRecord.microphone
            onChanged: on => Config.options.screenRecord.microphone = on
        }
        SettingRow {
            readonly property string path: Config.options.screenSnip.savePath
            icon: "photo_library"
            title: Translation.tr("Screenshots")
            subtitle: path.length > 0 ? root.short(path) : Translation.tr("They are only copied, to paste them")
            SettingButton {
                visible: Config.options.screenSnip.savePath.length > 0
                symbol: "close"
                tip: Translation.tr("Only copy the screenshots")
                onClicked: Config.options.screenSnip.savePath = ""
            }
            SettingButton {
                buttonText: Translation.tr("Change…")
                Accessible.name: Translation.tr("Change the folder of the screenshots")
                onClicked: folder.pick(Config.options.screenSnip.savePath, path => Config.options.screenSnip.savePath = path)
            }
        }
    }

    FolderDialog {
        id: folder
        property var then: null
        function pick(current: string, then: var) {
            folder.then = then;
            if (current.startsWith("/")) folder.currentFolder = `file://${current.split("/").map(encodeURIComponent).join("/")}`;
            folder.open();
        }
        title: Translation.tr("Choose a folder")
        onAccepted: then?.(decodeURIComponent(`${selectedFolder}`.replace(/^file:\/\//, "")))
    }

    SettingDialog {
        id: instructions
        title: Translation.tr("Instructions for the assistant")
        description: Translation.tr("What is between braces, such as {DATETIME}, is replaced by its value.")
        dialogWidth: 760
        onOpened: {
            prompt.cursorPosition = 0;
            area.contentY = 0;
            prompt.forceActiveFocus();
        }
        onAccepted: {
            Config.options.ai.systemPrompt = prompt.text;
            instructions.close();
        }
        Rectangle {
            Layout.fillWidth: true
            implicitHeight: Math.max(180, (instructions.parent?.height ?? 700) - 330)
            radius: Appearance.rounding.normal
            color: Appearance.colors.colSurfaceContainerLow
            border.width: prompt.activeFocus ? 2 : 1
            border.color: prompt.activeFocus ? Appearance.colors.colPrimary : Appearance.colors.colOutlineVariant
            StyledFlickable {
                id: area
                anchors { fill: parent; margins: 4 }
                clip: true
                contentWidth: width
                contentHeight: prompt.implicitHeight
                ScrollBar.vertical: StyledScrollBar {}
                StyledTextArea {
                    id: prompt
                    width: area.width
                    padding: 12
                    leftPadding: Translation.rightToLeft ? 18 : 12
                    rightPadding: Translation.rightToLeft ? 12 : 18
                    wrapMode: TextEdit.WrapAtWordBoundaryOrAnywhere
                    textFormat: TextEdit.PlainText
                    selectByMouse: true
                    background: null
                    color: Appearance.colors.colOnSurface
                    Accessible.name: instructions.title
                    KeyNavigation.priority: KeyNavigation.BeforeItem
                    Keys.onTabPressed: event => {
                        event.accepted = true;
                        nextItemInFocusChain().forceActiveFocus(Qt.TabFocusReason);
                    }
                    Keys.onBacktabPressed: event => {
                        event.accepted = true;
                        nextItemInFocusChain(false).forceActiveFocus(Qt.BacktabFocusReason);
                    }
                    // What is being written stays in sight.
                    onCursorRectangleChanged: {
                        if (!activeFocus) return;
                        if (cursorRectangle.y < area.contentY) area.contentY = Math.max(0, cursorRectangle.y - 12);
                        else if (cursorRectangle.y + cursorRectangle.height > area.contentY + area.height)
                            area.contentY = cursorRectangle.y + cursorRectangle.height - area.height + 12;
                    }
                }
            }
        }
    }
}
