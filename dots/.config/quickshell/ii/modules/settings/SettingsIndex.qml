pragma Singleton
import QtQuick
import Quickshell
import qs.services

/**
 * The pages of the settings and what can be searched in them. `entries` are [text, section];
 * `words` are other names by which people look for the same thing.
 */
Singleton {
    readonly property var groups: [
        {
            name: Translation.tr("System"),
            pages: [
                { id: "network", icon: "wifi", name: Translation.tr("Network"), file: "system/NetworkPage.qml",
                    words: Translation.tr("internet wi-fi wireless ethernet cable router password proxy"),
                    entries: [[Translation.tr("Wi-Fi"), "wifi"], [Translation.tr("Hidden network"), "wifi"], [Translation.tr("Airplane mode"), "airplane"], [Translation.tr("Wired"), "wired"], [Translation.tr("Share the internet"), "hotspot"], [Translation.tr("VPN"), "vpn"], [Translation.tr("DNS servers"), "wifi"], [Translation.tr("IP address"), "wifi"]] },
                { id: "bluetooth", icon: "bluetooth", name: Translation.tr("Bluetooth"), file: "system/BluetoothPage.qml",
                    words: Translation.tr("headphones pair mouse keyboard wireless device"), entries: [[Translation.tr("Pair a device"), "nearby"]] },
                { id: "sound", icon: "volume_up", name: Translation.tr("Sound"), file: "system/SoundPage.qml",
                    words: Translation.tr("audio volume speakers headphones microphone"),
                    entries: [[Translation.tr("Output"), "output"], [Translation.tr("Input"), "input"], [Translation.tr("Volume of each application"), "apps"]] },
                { id: "displays", icon: "monitor", name: Translation.tr("Displays"), file: "system/DisplaysPage.qml",
                    words: Translation.tr("screen monitor size zoom projector"),
                    entries: [[Translation.tr("Resolution"), "screen"], [Translation.tr("Refresh rate"), "screen"], [Translation.tr("Scale"), "screen"], [Translation.tr("Rotation"), "screen"], ["HDR", "screen"], [Translation.tr("Change to HDR in full screen"), "screen"], [Translation.tr("Automatic rotation"), "turn"], [Translation.tr("Night light"), "night"]] },
                { id: "input", icon: "keyboard", name: Translation.tr("Keyboard and mouse"), file: "system/InputPage.qml",
                    words: Translation.tr("typing language layout touchpad pointer scroll"),
                    entries: [[Translation.tr("Keyboard layouts"), "layouts"], [Translation.tr("Key repeat"), "keys"], [Translation.tr("Pointer speed"), "mouse"], [Translation.tr("Touchpad"), "touchpad"]] },
                { id: "power", icon: "bolt", name: Translation.tr("Power"), file: "system/PowerPage.qml",
                    words: Translation.tr("battery energy sleep suspend saver hibernate"),
                    entries: [[Translation.tr("Power mode"), "mode"], [Translation.tr("Limit the charge"), "limit"], [Translation.tr("Turn off the screen"), "idle"], [Translation.tr("Lock the session"), "idle"], [Translation.tr("Suspend"), "idle"], [Translation.tr("When closing the lid"), "lid"], [Translation.tr("Hibernation"), "hibernation"], [Translation.tr("Hibernate after suspending"), "hibernation"]] },
                { id: "notifications", icon: "notifications", name: Translation.tr("Notifications"), file: "system/NotificationsPage.qml",
                    words: Translation.tr("alerts popups silence"), entries: [[Translation.tr("Do not disturb"), "general"]] },
                { id: "time", icon: "schedule", name: Translation.tr("Date and time"), file: "system/TimePage.qml",
                    words: Translation.tr("clock hour ntp"),
                    entries: [[Translation.tr("Time zone"), "clock"], [Translation.tr("Automatic time"), "clock"], [Translation.tr("24-hour clock"), "format"], [Translation.tr("First day of the week"), "format"], [Translation.tr("World clocks"), "world"]] },
                { id: "alarms", icon: "alarm", name: Translation.tr("Alarms and timers"), file: "system/AlarmsPage.qml",
                    words: Translation.tr("wake up countdown reminder"), entries: [[Translation.tr("Alarms"), "alarms"], [Translation.tr("Timers"), "timers"]] },
                { id: "calendar", icon: "calendar_month", name: Translation.tr("Calendar"), file: "system/CalendarPage.qml",
                    words: Translation.tr("events agenda appointments birthday ics"), entries: [[Translation.tr("Import a calendar"), "file"], [Translation.tr("Export the calendar"), "file"]] },
                { id: "users", icon: "group", name: Translation.tr("Users"), file: "system/UsersPage.qml",
                    words: Translation.tr("account photo picture administrator login"),
                    entries: [[Translation.tr("Password"), "me"], [Translation.tr("Enter without a password"), "me"], [Translation.tr("Fingerprint"), "fingerprint"], [Translation.tr("Add a user"), "others"]] },
                { id: "language", icon: "language", name: Translation.tr("Language and region"), file: "system/LanguagePage.qml",
                    words: Translation.tr("translation country currency locale"), entries: [[Translation.tr("Language"), "language"], [Translation.tr("Formats"), "language"]] },
                { id: "apps", icon: "apps", name: Translation.tr("Applications"), file: "system/AppsPage.qml",
                    words: Translation.tr("programs open with autostart"),
                    entries: [[Translation.tr("Install and remove programs"), "programs"], [Translation.tr("Updates"), "programs"], [Translation.tr("System copies"), "programs"], [Translation.tr("Default applications"), "defaults"], [Translation.tr("Web browser"), "defaults"], [Translation.tr("Terminal"), "defaults"], [Translation.tr("Applications at startup"), "startup"]] },
                { id: "games", icon: "sports_esports", name: Translation.tr("Games"), file: "system/GamesPage.qml",
                    words: Translation.tr("graphics card driver nvidia amd steam proton gamepad play"),
                    entries: [[Translation.tr("Graphics card"), "card"], [Translation.tr("NVIDIA driver"), "card"], ["Steam", "play"], [Translation.tr("Controllers"), "controllers"], [Translation.tr("Less delay in full screen"), "delay"]] },
                { id: "firmware", icon: "memory", name: Translation.tr("Firmware"), file: "system/FirmwarePage.qml",
                    words: Translation.tr("bios uefi board update motherboard disk dock accessory fwupd lvfs secure boot keys signature"),
                    entries: [[Translation.tr("Update the BIOS"), "devices"], [Translation.tr("Secure Boot"), "secure-boot"], [Translation.tr("Send how the updates went"), "privacy"]] },
                { id: "storage", icon: "hard_drive", name: Translation.tr("Storage"), file: "system/StoragePage.qml",
                    words: Translation.tr("disk space cache trash clean encryption password recovery key health smart temperature failing"), entries: [[Translation.tr("Free up space"), "clean"], [Translation.tr("Disks"), "disks"], [Translation.tr("Disk health"), "health"], [Translation.tr("Disk encryption"), "encryption"], [Translation.tr("Recovery key"), "encryption"]] },
                { id: "backup", icon: "settings_backup_restore", name: Translation.tr("Backups"), file: "system/BackupPage.qml",
                    words: Translation.tr("copy files external disk restore recover lost"),
                    entries: [[Translation.tr("Restore files"), "restore"], [Translation.tr("What is copied"), "what"]] },
                { id: "printers", icon: "print", name: Translation.tr("Printers"), file: "system/PrintersPage.qml",
                    words: Translation.tr("print paper ink toner queue cups"),
                    entries: [[Translation.tr("Add a printer"), "printers"], [Translation.tr("Print queue"), "queue"]] },
                { id: "scanner", icon: "document_scanner", name: Translation.tr("Scanner"), file: "system/ScannerPage.qml",
                    words: Translation.tr("scan digitize document photocopy pdf"), entries: [] },
                { id: "firewall", icon: "shield", name: Translation.tr("Firewall"), file: "system/FirewallPage.qml",
                    words: Translation.tr("security protection ports block network"),
                    entries: [[Translation.tr("Let a program in"), "allowed"]] },
                { id: "accessibility", icon: "accessibility_new", name: Translation.tr("Accessibility"), file: "system/AccessibilityPage.qml",
                    words: Translation.tr("vision large see"),
                    entries: [[Translation.tr("Text size"), "vision"], [Translation.tr("High contrast"), "vision"], [Translation.tr("Magnifier"), "vision"], [Translation.tr("Color filter"), "vision"],
                        [Translation.tr("Screen reader"), "reader"], [Translation.tr("Sticky keys"), "keys"], [Translation.tr("Reduce motion"), "motion"]] },
                { id: "device", icon: "computer", name: Translation.tr("About this computer"), file: "system/DevicePage.qml",
                    words: Translation.tr("version hardware processor memory report bug crash log help"), entries: [[Translation.tr("Computer name"), "device"], [Translation.tr("Long-term support kernel (LTS)"), "kernel"], [Translation.tr("Error report"), "report"], [Translation.tr("Copy the summary"), "report"]] },
                { id: "check", icon: "fact_check", name: Translation.tr("Check this computer"), file: "system/CheckPage.qml",
                    words: Translation.tr("test diagnosis first day everything works hardware report problem"), entries: [[Translation.tr("Suspend twice"), "sleep"], [Translation.tr("What only you can see"), "questions"], [Translation.tr("Report"), "report"]] }
            ]
        },
        {
            name: Translation.tr("Personalization"),
            pages: [
                { id: "quick", icon: "palette", name: Translation.tr("Appearance"), file: "QuickConfig.qml",
                    words: Translation.tr("wallpaper background colors dark light theme look"),
                    entries: [
                        [Translation.tr("Wallpaper"), "wallpaper"], [Translation.tr("Colors"), "colors"], [Translation.tr("Color style"), "colors"],
                        [Translation.tr("Transparency"), "colors"], [Translation.tr("Screen"), "screen"], [Translation.tr("Round the corners of the screen"), "screen"]] },
                { id: "background", icon: "wallpaper", name: Translation.tr("Desktop"), file: "BackgroundConfig.qml",
                    words: Translation.tr("wallpaper background widgets clock weather parallax"),
                    entries: [
                        [Translation.tr("Clock"), "clock"], [Translation.tr("Show a clock on the desktop"), "clock"], [Translation.tr("Show only when locked"), "clock"],
                        [Translation.tr("Place of the clock"), "clock"], [Translation.tr("Clock style"), "clock"],
                        [Translation.tr("Clock style on the lock screen"), "clock"], [Translation.tr("Clock with hands"), "dial"], [Translation.tr("Dial"), "dial"],
                        [Translation.tr("Hour hand"), "dial"], [Translation.tr("Minute hand"), "dial"], [Translation.tr("Show the seconds"), "dial"],
                        [Translation.tr("Second hand"), "dial"], [Translation.tr("Date"), "dial"], [Translation.tr("Hour marks"), "dial"],
                        [Translation.tr("Digits in the middle"), "dial"], [Translation.tr("Waves of the edge"), "dial"], [Translation.tr("Digital clock"), "digits"],
                        [Translation.tr("Show date"), "digits"], [Translation.tr("Hours above the minutes"), "digits"], [Translation.tr("Animate time change"), "digits"],
                        [Translation.tr("Use adaptive alignment"), "digits"], [Translation.tr("Font of the clock"), "digits"],
                        [Translation.tr("Size of the digits"), "digits"], [Translation.tr("Thickness"), "digits"], [Translation.tr("Width"), "digits"],
                        [Translation.tr("Roundness"), "digits"], [Translation.tr("Quote"), "quote"], [Translation.tr("Show a quote below the clock"), "quote"],
                        [Translation.tr("Text of the quote"), "quote"], [Translation.tr("Weather"), "weather"],
                        [Translation.tr("Show the weather on the desktop"), "weather"], [Translation.tr("Place of the weather"), "weather"],
                        [Translation.tr("Motion of the wallpaper"), "motion"], [Translation.tr("It moves when changing workspace"), "motion"],
                        [Translation.tr("It moves when opening a side panel"), "motion"], [Translation.tr("Up and down"), "motion"],
                        [Translation.tr("Wallpaper zoom"), "motion"]] },
                { id: "bar", icon: "toast", iconRotation: 180, name: Translation.tr("Bar"), file: "BarConfig.qml",
                    words: Translation.tr("top panel tray icons workspaces"),
                    entries: [
                        [Translation.tr("Bar position"), "position"], [Translation.tr("Automatically hide"), "position"],
                        [Translation.tr("Shape of the bar"), "position"], [Translation.tr("How its parts are told apart"), "position"],
                        [Translation.tr("What it shows"), "content"], [Translation.tr("Weather"), "content"],
                        [Translation.tr("How many notifications are unread"), "content"], [Translation.tr("Details only with a click"), "content"],
                        [Translation.tr("Buttons"), "buttons"], [Translation.tr("Screen snip"), "buttons"], [Translation.tr("Record the screen"), "buttons"],
                        [Translation.tr("Color picker"), "buttons"], [Translation.tr("Keyboard toggle"), "buttons"], [Translation.tr("Mic toggle"), "buttons"],
                        [Translation.tr("Dark/Light toggle"), "buttons"], [Translation.tr("Power mode"), "buttons"],
                        [Translation.tr("Free the graphics card"), "buttons"], [Translation.tr("Icons of the applications"), "tray"],
                        [Translation.tr("Always in sight"), "tray"], [Translation.tr("In the colors of the wallpaper"), "tray"],
                        [Translation.tr("Workspaces"), "workspaces"], [Translation.tr("Workspaces shown"), "workspaces"],
                        [Translation.tr("Icon of the application that is in each one"), "workspaces"],
                        [Translation.tr("Icons in the colors of the wallpaper"), "workspaces"], [Translation.tr("Always show numbers"), "workspaces"],
                        [Translation.tr("How long Super is held to see them"), "workspaces"], [Translation.tr("Number style"), "workspaces"]] },
                { id: "interface", icon: "bottom_app_bar", name: Translation.tr("Panels and lock"), file: "InterfaceConfig.qml",
                    words: Translation.tr("interface sidebars dock overview lock screenshots game crosshair"),
                    entries: [
                        [Translation.tr("Dock"), "dock"], [Translation.tr("Show the dock"), "dock"], [Translation.tr("Always in sight when starting"), "dock"],
                        [Translation.tr("Hover to reveal"), "dock"], [Translation.tr("Dock icons in the colors of the wallpaper"), "dock"],
                        [Translation.tr("Side panels"), "sidebars"], [Translation.tr("Translator in the left panel"), "sidebars"],
                        [Translation.tr("Buttons of the right panel"), "sidebars"], [Translation.tr("Columns of buttons"), "sidebars"],
                        [Translation.tr("Sliders in the right panel"), "sidebars"], [Translation.tr("Brightness slider"), "sidebars"],
                        [Translation.tr("Volume slider"), "sidebars"], [Translation.tr("Microphone slider"), "sidebars"],
                        [Translation.tr("Corners of the screen"), "corners"], [Translation.tr("Open the side panels from the corners"), "corners"],
                        [Translation.tr("Without a click"), "corners"], [Translation.tr("Use the bottom corners"), "corners"],
                        [Translation.tr("Brightness and volume with the wheel"), "corners"], [Translation.tr("Overview"), "overview"],
                        [Translation.tr("Show the workspaces when searching"), "overview"], [Translation.tr("Rows"), "overview"], [Translation.tr("Columns"), "overview"],
                        [Translation.tr("Size of each workspace"), "overview"], [Translation.tr("Order of the columns"), "overview"],
                        [Translation.tr("Order of the rows"), "overview"], [Translation.tr("Icon in the center of each window"), "overview"],
                        [Translation.tr("Lock screen"), "lock"], [Translation.tr("Lock when starting the session"), "lock"],
                        [Translation.tr("Ask for the password to turn off or restart"), "lock"], [Translation.tr("Open the keyring when unlocking"), "lock"],
                        [Translation.tr("Clock in the center"), "lock"], [Translation.tr("Say that it is locked"), "lock"],
                        [Translation.tr("Shapes instead of dots in the password"), "lock"], [Translation.tr("Blur the wallpaper"), "lock"],
                        [Translation.tr("Zoom of the blurred wallpaper"), "lock"], [Translation.tr("Screenshots"), "screenshots"],
                        [Translation.tr("Suggest the windows"), "screenshots"], [Translation.tr("Suggest the panels"), "screenshots"],
                        [Translation.tr("Suggest the images that are on the screen"), "screenshots"], [Translation.tr("Show aim lines"), "screenshots"],
                        [Translation.tr("Search with Google Lens"), "screenshots"], [Translation.tr("On-screen display"), "osd"],
                        [Translation.tr("How long the volume and the brightness are shown"), "osd"], [Translation.tr("Game panel"), "game"],
                        [Translation.tr("Enable opening zoom animation"), "game"], [Translation.tr("Darken screen"), "game"],
                        [Translation.tr("Code of the crosshair"), "game"], [Translation.tr("Floating image"), "game"]] },
                { id: "general", icon: "tune", name: Translation.tr("General"), file: "GeneralConfig.qml",
                    words: Translation.tr("audio battery sounds anime privacy"),
                    entries: [
                        [Translation.tr("Volume"), "volume"], [Translation.tr("Protect the ears"), "volume"], [Translation.tr("How much it can go up at once"), "volume"],
                        [Translation.tr("Volume limit"), "volume"], [Translation.tr("Alert sounds"), "sounds"], [Translation.tr("Battery alerts"), "sounds"],
                        [Translation.tr("Pomodoro"), "sounds"], [Translation.tr("Battery"), "battery"], [Translation.tr("Tell when it is low"), "battery"],
                        [Translation.tr("Insist when it is almost empty"), "battery"], [Translation.tr("Suspend before it runs out"), "battery"],
                        [Translation.tr("Suspend with"), "battery"], [Translation.tr("Tell when it is charged"), "battery"],
                        [Translation.tr("Anime and adult content"), "content"], [Translation.tr("Anime images"), "content"],
                        [Translation.tr("Hide the wallpaper in public places"), "content"], [Translation.tr("Hide copied images in public places"), "content"]] },
                { id: "services", icon: "cloud", name: Translation.tr("Services"), file: "ServicesConfig.qml",
                    words: Translation.tr("ai assistant gemini search engine weather folders"),
                    entries: [
                        [Translation.tr("Artificial intelligence"), "assistant"], [Translation.tr("Assistant in the left panel"), "assistant"],
                        [Translation.tr("Instructions for the assistant"), "assistant"], [Translation.tr("Search"), "search"],
                        [Translation.tr("Find files in the launcher"), "search"], [Translation.tr("Search engine"), "search"],
                        [Translation.tr("Address of the search engine"), "search"], [Translation.tr("Weather"), "weather"],
                        [Translation.tr("Where the computer is"), "weather"], [Translation.tr("City name"), "weather"], [Translation.tr("Units"), "weather"],
                        [Translation.tr("How often it is checked"), "weather"], [Translation.tr("Save paths"), "saving"], [Translation.tr("Screen recordings"), "saving"], [Translation.tr("Record the microphone with the screen"), "saving"],
                        [Translation.tr("Screenshots"), "saving"]] },
                { id: "advanced", icon: "construction", name: Translation.tr("Advanced"), file: "AdvancedConfig.qml",
                    words: Translation.tr("fonts terminal prefixes symbols language hyprlock polling"),
                    entries: [
                        [Translation.tr("Colors of the wallpaper"), "colors"], [Translation.tr("Umbra and the applications"), "colors"],
                        [Translation.tr("Qt apps"), "colors"], [Translation.tr("Terminal"), "colors"], [Translation.tr("Force dark mode in terminal"), "colors"],
                        [Translation.tr("Terminal colors close to the wallpaper"), "colors"], [Translation.tr("How far they can move away from the original"), "colors"],
                        [Translation.tr("Contrast of the terminal text"), "colors"], [Translation.tr("Fonts"), "fonts"], [Translation.tr("Main font"), "fonts"],
                        [Translation.tr("Title font"), "fonts"], [Translation.tr("Numbers font"), "fonts"], [Translation.tr("Font of the long texts"), "fonts"],
                        [Translation.tr("Expressive font"), "fonts"], [Translation.tr("Font of the code"), "fonts"], [Translation.tr("Font of the key symbols"), "fonts"],
                        [Translation.tr("Language of Umbra"), "language"], [Translation.tr("Only for Umbra, another language"), "language"],
                        [Translation.tr("Translate it with Gemini"), "language"], [Translation.tr("Cheat sheet"), "keys"], [Translation.tr("Super key symbol"), "keys"],
                        [Translation.tr("Symbols for Ctrl, Alt and Shift"), "keys"], [Translation.tr("Use symbols for function keys"), "keys"],
                        [Translation.tr("Symbols for the buttons and the wheel of the mouse"), "keys"], [Translation.tr("One box for each key"), "keys"],
                        [Translation.tr("Size of the keys"), "keys"], [Translation.tr("Size of the descriptions"), "keys"], [Translation.tr("Launcher"), "prefixes"],
                        [Translation.tr("Actions"), "prefixes"], [Translation.tr("Clipboard"), "prefixes"], [Translation.tr("Emojis"), "prefixes"],
                        [Translation.tr("Calculations"), "prefixes"], [Translation.tr("Terminal commands"), "prefixes"], [Translation.tr("Web search"), "prefixes"],
                        [Translation.tr("Forgive more typing mistakes"), "prefixes"], [Translation.tr("Clocks"), "clock"],
                        [Translation.tr("AM and PM in capital letters"), "clock"], [Translation.tr("Gemini chooses the clock with hands"), "clock"],
                        [Translation.tr("Softer waves in its edge"), "clock"], [Translation.tr("Turn it without stopping"), "clock"],
                        [Translation.tr("Area of the corners"), "corners"], [Translation.tr("Show the area"), "corners"],
                        [Translation.tr("Width of the area"), "corners"], [Translation.tr("Height of the area"), "corners"],
                        [Translation.tr("Without a click at the very tip"), "corners"], [Translation.tr("Distance from the edge to the tip"), "corners"],
                        [Translation.tr("Circling to search"), "circle"], [Translation.tr("Stroke width"), "circle"],
                        [Translation.tr("Margin around what is circled"), "circle"], [Translation.tr("Music Recognition"), "music"],
                        [Translation.tr("How long it listens at most"), "music"], [Translation.tr("How often it tries"), "music"],
                        [Translation.tr("How it works inside"), "inside"], [Translation.tr("Lock with Hyprlock"), "inside"],
                        [Translation.tr("Keep the right panel ready"), "inside"], [Translation.tr("Choose the wallpaper in a window of files"), "inside"],
                        [Translation.tr("How often the use of the computer is measured"), "inside"],
                        [Translation.tr("How Umbra introduces itself to websites"), "inside"], [Translation.tr("Settings file"), "inside"]] },
                { id: "about", icon: "info", name: Translation.tr("About Umbra"), file: "About.qml",
                    words: Translation.tr("version credits license website help"),
                    entries: [
                        [Translation.tr("Website"), "umbra"], [Translation.tr("Guide"), "umbra"], [Translation.tr("Issues"), "umbra"],
                        [Translation.tr("System"), "system"], [Translation.tr("Website of the system"), "system"], [Translation.tr("Documentation"), "system"],
                        [Translation.tr("Help & Support"), "system"], [Translation.tr("Report a Bug"), "system"], [Translation.tr("Privacy Policy"), "system"],
                        [Translation.tr("Credits"), "credits"], [Translation.tr("Original project"), "credits"], [Translation.tr("Donate to end-4"), "credits"]] }
            ]
        }
    ]
    readonly property var pages: groups.reduce((all, g) => all.concat(g.pages), [])

    function plain(text: string): string {
        return text.normalize("NFD").replace(/[\u0300-\u036f-]/g, "").toLowerCase();
    }

    /** [{page, name, detail, icon, section}], the best ones first. */
    function search(text: string): var {
        const words = plain(text).split(/\s+/).filter(w => w.length > 0);
        if (words.length === 0) return [];
        const fits = t => {
            const p = plain(t);
            return words.every(w => p.includes(w));
        };
        const found = [];
        for (const page of pages) {
            const starts = plain(page.name).startsWith(words[0]);
            if (fits(page.name)) found.push({ score: starts ? 0 : 1, page: page.id, name: page.name, detail: "", icon: page.icon, section: "" });
            else if (fits(`${page.name} ${page.words}`)) found.push({ score: 3, page: page.id, name: page.name, detail: "", icon: page.icon, section: "" });
            for (const [name, section] of page.entries)
                if (fits(name) || fits(`${name} ${page.name}`) && !fits(page.name))
                    found.push({ score: plain(name).startsWith(words[0]) ? 0.5 : 2, page: page.id, name: name, detail: page.name, icon: page.icon, section: section });
        }
        return found.map((hit, i) => ({ hit, i })).sort((a, b) => a.hit.score - b.hit.score || a.i - b.i).slice(0, 12).map(e => e.hit);
    }
}
