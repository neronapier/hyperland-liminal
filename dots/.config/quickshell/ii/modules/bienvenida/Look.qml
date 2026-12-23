pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Io
import qs.services
import qs.modules.common
import qs.modules.common.functions

/** Changes light or dark and the wallpaper, one change at a time. */
Singleton {
    id: root

    readonly property string folder: FileUtils.trimFileProtocol(`${Directories.assetsPath}/images`)
    readonly property var families: [
        { name: Translation.tr("Threshold"), dark: "liminal_wallpaper.jpg", light: "liminal_wallpaper-light.jpg" },
        { name: Translation.tr("Arcades"), dark: "arcadas-dark.jpg", light: "arcadas-light.jpg" },
        { name: Translation.tr("Eclipse"), dark: "eclipse.jpg", light: "eclipse.jpg" }
    ]
    readonly property var familyInUse: {
        const path = FileUtils.trimFileProtocol(Config.options.background.wallpaperPath);
        return families.find(f => path === `${folder}/${f.dark}` || path === `${folder}/${f.light}`) ?? null;
    }
    property string error: ""
    readonly property bool busy: proc.running
    property var waiting: null

    function picture(family, dark) {
        return `file://${folder}/${dark ? family.dark : family.light}`;
    }
    function setDark(dark) {
        run(["--mode", dark ? "dark" : "light", "--noswitch"]);
    }
    function setFamily(family) {
        run([`${folder}/${Appearance.m3colors.darkmode ? family.dark : family.light}`]);
    }
    /** Asks for the image in a window. */
    function pick() {
        run([]);
    }
    function run(args) {
        if (proc.running) {
            waiting = args;
            return;
        }
        error = "";
        proc.command = ["liminal", "wallpaper", ...args];
        proc.running = true;
    }

    Process {
        id: proc
        stderr: StdioCollector { id: errors }
        onExited: code => {
            if (code !== 0)
                root.error = errors.text.trim().split("\n").pop().replace(/^liminal: /, "") || Translation.tr("The look could not be changed");
            const next = root.waiting;
            root.waiting = null;
            if (next)
                root.run(next);
        }
    }
}
