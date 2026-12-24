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
                { id: "quick", icon: "instant_mix", name: Translation.tr("Quick"), file: "QuickConfig.qml", words: Translation.tr("wallpaper colors dark light theme"), entries: [] },
                { id: "general", icon: "browse", name: Translation.tr("General"), file: "GeneralConfig.qml", words: "", entries: [] },
                { id: "bar", icon: "toast", iconRotation: 180, name: Translation.tr("Bar"), file: "BarConfig.qml", words: "", entries: [] },
                { id: "background", icon: "texture", name: Translation.tr("Background"), file: "BackgroundConfig.qml", words: Translation.tr("wallpaper"), entries: [] },
                { id: "interface", icon: "bottom_app_bar", name: Translation.tr("Interface"), file: "InterfaceConfig.qml", words: "", entries: [] },
                { id: "services", icon: "settings", name: Translation.tr("Services"), file: "ServicesConfig.qml", words: "", entries: [] },
                { id: "advanced", icon: "construction", name: Translation.tr("Advanced"), file: "AdvancedConfig.qml", words: "", entries: [] },
                { id: "about", icon: "info", name: Translation.tr("About Umbra"), file: "About.qml", words: "", entries: [] }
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
