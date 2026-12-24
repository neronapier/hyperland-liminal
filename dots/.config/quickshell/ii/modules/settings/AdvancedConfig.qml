import QtQuick
import Quickshell
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** What few people need: how things are done inside, exact measures and symbols. */
SettingPage {
    id: root
    title: Translation.tr("Advanced")

    SettingGroup {
        id: theming
        readonly property var options: Config.options.appearance.wallpaperTheming
        readonly property var terminal: options.terminalGenerationProps
        section: "colors"
        title: Translation.tr("Colors of the wallpaper")
        description: Translation.tr("Where they reach, and how they are mixed with the ones of the terminal")
        // Once what has changed is in the file, which is where it is read from
        Timer {
            id: recolor
            interval: 400
            onTriggered: Quickshell.execDetached(["liminal", "wallpaper", "--noswitch"])
        }
        component Mix: SettingSlider {
            enabled: theming.options.enableAppsAndShell && theming.options.enableTerminal
            stepSize: 0.05
        }
        SettingSwitch {
            icon: "hardware"
            title: Translation.tr("Umbra and the applications")
            subtitle: Translation.tr("Off, the current colors stay, and choosing light or dark does not change them")
            checked: theming.options.enableAppsAndShell
            onChanged: on => {
                theming.options.enableAppsAndShell = on;
                recolor.restart();
            }
        }
        SettingSwitch {
            enabled: theming.options.enableAppsAndShell
            icon: "widgets"
            title: Translation.tr("Qt apps")
            checked: theming.options.enableQtApps
            onChanged: on => {
                theming.options.enableQtApps = on;
                recolor.restart();
            }
        }
        SettingSwitch {
            enabled: theming.options.enableAppsAndShell
            icon: "terminal"
            title: Translation.tr("Terminal")
            checked: theming.options.enableTerminal
            onChanged: on => {
                theming.options.enableTerminal = on;
                recolor.restart();
            }
        }
        SettingSwitch {
            enabled: theming.options.enableAppsAndShell && theming.options.enableTerminal
            icon: "dark_mode"
            title: Translation.tr("Force dark mode in terminal")
            checked: theming.terminal.forceDarkMode
            onChanged: on => {
                theming.terminal.forceDarkMode = on;
                recolor.restart();
            }
        }
        Mix {
            icon: "invert_colors"
            title: Translation.tr("Terminal colors close to the wallpaper")
            value: theming.terminal.harmony
            onPicked: v => {
                theming.terminal.harmony = Math.round(v * 100) / 100;
                recolor.restart();
            }
        }
        Mix {
            icon: "gradient"
            title: Translation.tr("How far they can move away from the original")
            to: 100
            stepSize: 5
            format: v => `${Math.round(v)}°`
            value: theming.terminal.harmonizeThreshold
            onPicked: v => {
                theming.terminal.harmonizeThreshold = Math.round(v);
                recolor.restart();
            }
        }
        Mix {
            icon: "format_color_text"
            title: Translation.tr("Contrast of the terminal text")
            value: theming.terminal.termFgBoost
            onPicked: v => {
                theming.terminal.termFgBoost = Math.round(v * 100) / 100;
                recolor.restart();
            }
        }
    }

    SettingGroup {
        id: fonts
        readonly property var options: Config.options.appearance.fonts
        section: "fonts"
        title: Translation.tr("Fonts")
        component Face: SettingRow {
            id: face
            property string use
            subtitle: fonts.options[face.use]
            clickable: true
            onClicked: picker.pick(face.title, fonts.options[face.use], family => fonts.options[face.use] = family)
        }
        Face {
            use: "main"
            icon: "text_format"
            title: Translation.tr("Main font")
        }
        Face {
            use: "title"
            icon: "title"
            title: Translation.tr("Title font")
        }
        Face {
            use: "numbers"
            icon: "123"
            title: Translation.tr("Numbers font")
        }
        Face {
            use: "reading"
            icon: "article"
            title: Translation.tr("Font of the long texts")
        }
        Face {
            use: "expressive"
            icon: "brush"
            title: Translation.tr("Expressive font")
        }
        Face {
            use: "monospace"
            icon: "code"
            title: Translation.tr("Font of the code")
        }
        Face {
            use: "iconNerd"
            icon: "emoji_symbols"
            title: Translation.tr("Font of the key symbols")
        }
    }
    FontPicker { id: picker }

    SettingGroup {
        section: "language"
        title: Translation.tr("Language of Umbra")
        description: Translation.tr("The one of the system is changed in Language and region")
        SettingChoice {
            icon: "language"
            title: Translation.tr("Only for Umbra, another language")
            choiceWidth: 260
            value: Config.options.language.ui
            options: [
                { value: "auto", name: Translation.tr("The one of the system") },
                ...Translation.allAvailableLanguages.map(l => ({ value: l, name: Translation.nameOf(l) }))
            ]
            onPicked: value => Config.options.language.ui = value
        }
        SettingText {
            id: locale
            icon: "translate"
            title: Translation.tr("Translate it with Gemini")
            subtitle: sent.running ? Translation.tr("In progress. A notification tells how it went.")
                : Translation.tr("Code of the language, such as fr_FR. It takes about two minutes and needs your Gemini key.")
            fieldWidth: 100
            placeholder: "fr_FR"
            property string code: Qt.locale().name
            value: code
            onEdited: text => locale.code = text
            SettingButton {
                buttonText: Translation.tr("Translate")
                enabled: /^[A-Za-z]{2,3}([_-][A-Za-z0-9]+)*$/.test(locale.code.trim())
                // On its own: it goes on if the window is closed. It is not disabled meanwhile, which would lose the keyboard.
                onClicked: {
                    if (sent.running) return;
                    Quickshell.execDetached(["liminal", "ai", "translate", locale.code.trim()]);
                    sent.restart();
                }
            }
            Timer {
                id: sent
                interval: 15000
            }
        }
    }

    SettingGroup {
        id: keys
        readonly property var options: Config.options.cheatsheet
        section: "keys"
        title: Translation.tr("Cheat sheet")
        description: Translation.tr("It opens with Super + F1")
        SettingChoice {
            leading: Item {
                implicitWidth: 24
                implicitHeight: 24
                KeyboardKey {
                    anchors.centerIn: parent
                    key: keys.options.superKey
                    pixelSize: Appearance.font.pixelSize.normal
                    Accessible.ignored: true
                }
            }
            title: Translation.tr("Super key symbol")
            choiceWidth: 190
            value: keys.options.superKey
            options: [
                [0xf05b3, "Windows 10"], [0xe8e5, "Windows 11"], [0xf0a21, "Windows XP"], [0xebc6, "Linux"], [0xf033d, "Tux"],
                [0xf08c7, "Arch Linux"], [0xf322, "EndeavourOS"], [0xf312, "Manjaro"], [0xe7e6, "Gentoo"], [0xe77d, "Debian"],
                [0xef72, "Ubuntu"], [0xf111b, "Red Hat"], [0xe7d9, "Fedora"], [0xf1b6, "Steam"], [0xe711, "Apple"],
                [0x2318, "Command"], [0xf0032, "Android"], [0xf07cd, "Google Assistant"], [0xf268, "Chrome"]
            ].map(([code, name]) => ({ value: String.fromCodePoint(code), name: name }))
            onPicked: value => keys.options.superKey = value
        }
        SettingSwitch {
            icon: "keyboard_option_key"
            title: Translation.tr("Symbols for Ctrl, Alt and Shift")
            subtitle: Translation.tr("Like the ones of a Mac")
            checked: keys.options.useMacSymbol
            onChanged: on => keys.options.useMacSymbol = on
        }
        SettingSwitch {
            icon: "function"
            title: Translation.tr("Use symbols for function keys")
            checked: keys.options.useFnSymbol
            onChanged: on => keys.options.useFnSymbol = on
        }
        SettingSwitch {
            icon: "mouse"
            title: Translation.tr("Symbols for the buttons and the wheel of the mouse")
            checked: keys.options.useMouseSymbol
            onChanged: on => keys.options.useMouseSymbol = on
        }
        SettingSwitch {
            icon: "splitscreen_right"
            title: Translation.tr("One box for each key")
            subtitle: Translation.tr("Off, the whole combination goes in one")
            checked: keys.options.splitButtons
            onChanged: on => keys.options.splitButtons = on
        }
        SettingSlider {
            icon: "format_size"
            title: Translation.tr("Size of the keys")
            from: 8
            to: 30
            stepSize: 1
            format: v => `${Math.round(v)} px`
            value: keys.options.fontSize.key
            onPicked: v => keys.options.fontSize.key = Math.round(v)
        }
        SettingSlider {
            icon: "text_fields"
            title: Translation.tr("Size of the descriptions")
            from: 8
            to: 30
            stepSize: 1
            format: v => `${Math.round(v)} px`
            value: keys.options.fontSize.comment
            onPicked: v => keys.options.fontSize.comment = Math.round(v)
        }
    }

    SettingGroup {
        section: "prefixes"
        title: Translation.tr("Launcher")
        description: Translation.tr("What is written first to search for only one thing")
        component Prefix: SettingText {
            id: prefix
            property string use
            needed: true
            fieldWidth: 90
            value: Config.options.search.prefix[prefix.use]
            onEdited: text => Config.options.search.prefix[prefix.use] = text.trim()
        }
        Prefix {
            use: "action"
            icon: "bolt"
            title: Translation.tr("Actions")
        }
        Prefix {
            use: "clipboard"
            icon: "content_paste"
            title: Translation.tr("Clipboard")
        }
        Prefix {
            use: "emojis"
            icon: "mood"
            title: Translation.tr("Emojis")
        }
        Prefix {
            use: "math"
            icon: "calculate"
            title: Translation.tr("Calculations")
        }
        Prefix {
            use: "shellCommand"
            icon: "terminal"
            title: Translation.tr("Terminal commands")
        }
        Prefix {
            use: "webSearch"
            icon: "travel_explore"
            title: Translation.tr("Web search")
        }
        SettingSwitch {
            icon: "spellcheck"
            title: Translation.tr("Forgive more typing mistakes")
            subtitle: Translation.tr("In exchange, it finds initials worse: GIMP may not appear")
            checked: Config.options.search.sloppy
            onChanged: on => Config.options.search.sloppy = on
        }
    }

    SettingGroup {
        id: clock
        readonly property var cookie: Config.options.background.widgets.clock.cookie
        section: "clock"
        title: Translation.tr("Clocks")
        SettingSwitch {
            enabled: DateTime.twelveHours
            icon: "match_case"
            title: Translation.tr("AM and PM in capital letters")
            subtitle: enabled ? "" : Translation.tr("Only with the 12-hour clock, in Date and time")
            checked: Config.options.time.format.includes("AP")
            onChanged: on => Config.options.time.format = on ? "h:mm AP" : "h:mm ap"
        }
        SettingSwitch {
            icon: "wand_stars"
            title: Translation.tr("Gemini chooses the clock with hands")
            subtitle: Translation.tr("It looks at each new wallpaper, which is sent to Google in a small size: do not use it with private photos. It needs your Gemini key.")
            checked: clock.cookie.aiStyling
            onChanged: on => clock.cookie.aiStyling = on
        }
        SettingSwitch {
            icon: "airwave"
            title: Translation.tr("Softer waves in its edge")
            subtitle: Translation.tr("More even with any number of them")
            checked: clock.cookie.useSineCookie
            onChanged: on => clock.cookie.useSineCookie = on
        }
        SettingSwitch {
            icon: "autoplay"
            title: Translation.tr("Turn it without stopping")
            subtitle: Translation.tr("It takes about half of a simple graphics card, and battery")
            checked: clock.cookie.constantlyRotate
            onChanged: on => clock.cookie.constantlyRotate = on
        }
    }

    SettingGroup {
        id: corners
        readonly property var open: Config.options.sidebar.cornerOpen
        section: "corners"
        title: Translation.tr("Area of the corners")
        description: Translation.tr("The one that opens the side panels")
        component Measure: SettingSlider {
            enabled: corners.open.enable
            stepSize: 1
            format: v => `${Math.round(v)} px`
        }
        SettingSwitch {
            enabled: corners.open.enable
            icon: "visibility"
            title: Translation.tr("Show the area")
            subtitle: Translation.tr("In color, to see how big it is")
            checked: corners.open.visualize
            onChanged: on => corners.open.visualize = on
        }
        Measure {
            icon: "arrow_range"
            title: Translation.tr("Width of the area")
            from: 1
            to: 300
            value: corners.open.cornerRegionWidth
            onPicked: v => corners.open.cornerRegionWidth = Math.round(v)
        }
        Measure {
            icon: "height"
            title: Translation.tr("Height of the area")
            from: 1
            to: 300
            value: corners.open.cornerRegionHeight
            onPicked: v => corners.open.cornerRegionHeight = Math.round(v)
        }
        SettingSwitch {
            enabled: corners.open.enable && !corners.open.clickless
            icon: "north_east"
            title: Translation.tr("Without a click at the very tip")
            subtitle: Translation.tr("The rest of the area still waits for the click")
            checked: corners.open.clicklessCornerEnd
            onChanged: on => corners.open.clicklessCornerEnd = on
        }
        Measure {
            enabled: corners.open.enable && !corners.open.clickless && corners.open.clicklessCornerEnd
            icon: "arrow_cool_down"
            title: Translation.tr("Distance from the edge to the tip")
            subtitle: Translation.tr("So that it does not open when running along the edge")
            from: 0
            to: 20
            value: corners.open.clicklessCornerVerticalOffset
            onPicked: v => corners.open.clicklessCornerVerticalOffset = Math.round(v)
        }
    }

    SettingGroup {
        section: "circle"
        title: Translation.tr("Circling to search")
        SettingSlider {
            icon: "line_weight"
            title: Translation.tr("Stroke width")
            from: 1
            to: 20
            stepSize: 1
            format: v => `${Math.round(v)} px`
            value: Config.options.regionSelector.circle.strokeWidth
            onPicked: v => Config.options.regionSelector.circle.strokeWidth = Math.round(v)
        }
        SettingSlider {
            icon: "padding"
            title: Translation.tr("Margin around what is circled")
            from: 0
            to: 100
            stepSize: 5
            format: v => `${Math.round(v)} px`
            value: Config.options.regionSelector.circle.padding
            onPicked: v => Config.options.regionSelector.circle.padding = Math.round(v)
        }
    }

    SettingGroup {
        section: "music"
        title: Translation.tr("Music Recognition")
        SettingSlider {
            icon: "timer_off"
            title: Translation.tr("How long it listens at most")
            from: 10
            to: 100
            stepSize: 2
            format: v => `${Math.round(v)} s`
            value: Config.options.musicRecognition.timeout
            onPicked: v => Config.options.musicRecognition.timeout = Math.round(v)
        }
        SettingSlider {
            icon: "av_timer"
            title: Translation.tr("How often it tries")
            from: 2
            to: 10
            stepSize: 1
            format: v => `${Math.round(v)} s`
            value: Config.options.musicRecognition.interval
            onPicked: v => Config.options.musicRecognition.interval = Math.round(v)
        }
    }

    SettingGroup {
        section: "inside"
        title: Translation.tr("How it works inside")
        SettingSwitch {
            icon: "lock"
            title: Translation.tr("Lock with Hyprlock")
            subtitle: Translation.tr("Another lock screen, with its own appearance. The options of the one of Umbra do not affect it.")
            checked: Config.options.lock.useHyprlock
            onChanged: on => Config.options.lock.useHyprlock = on
        }
        SettingSwitch {
            icon: "memory"
            title: Translation.tr("Keep the right panel ready")
            subtitle: Translation.tr("It opens at once, in exchange for about 15 MB of memory")
            checked: Config.options.sidebar.keepRightSidebarLoaded
            onChanged: on => Config.options.sidebar.keepRightSidebarLoaded = on
        }
        SettingSwitch {
            icon: "folder_open"
            title: Translation.tr("Choose the wallpaper in a window of files")
            subtitle: Translation.tr("Instead of the panel with thumbnails")
            checked: Config.options.wallpaperSelector.useSystemFileDialog
            onChanged: on => Config.options.wallpaperSelector.useSystemFileDialog = on
        }
        SettingSlider {
            icon: "monitoring"
            title: Translation.tr("How often the use of the computer is measured")
            subtitle: Translation.tr("Processor, memory and graphics card")
            from: 100
            to: 10000
            stepSize: 100
            format: v => `${(v / 1000).toLocaleString(Qt.locale(), "f", 1)} s`
            value: Config.options.resources.updateInterval
            onPicked: v => Config.options.resources.updateInterval = Math.round(v)
        }
        SettingText {
            wide: true
            needed: true
            icon: "badge"
            title: Translation.tr("How Umbra introduces itself to websites")
            subtitle: Translation.tr("The user agent. Some do not answer to unknown programs.")
            value: Config.options.networking.userAgent
            onEdited: text => Config.options.networking.userAgent = text
        }
        SettingRow {
            icon: "settings"
            title: Translation.tr("Settings file")
            subtitle: FileUtils.trimFileProtocol(Directories.shellConfigPath)
            SettingButton {
                buttonText: copied.running ? Translation.tr("Copied") : Translation.tr("Copy path")
                onClicked: {
                    Quickshell.clipboardText = FileUtils.trimFileProtocol(Directories.shellConfigPath);
                    copied.restart();
                }
                Timer {
                    id: copied
                    interval: 1500
                }
            }
        }
    }
}
