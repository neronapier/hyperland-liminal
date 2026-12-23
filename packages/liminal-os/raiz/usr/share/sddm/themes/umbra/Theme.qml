import QtQuick

// The colours of the last session of each user, which «liminal wallpaper» leaves in a folder that
// everybody can read. Without them, those of the default wallpaper.
QtObject {
    id: root
    property string user
    property url fallback
    property url background: fallback
    property var c: ({})
    property var uids: ({})

    readonly property color surface: c.surface_container ?? "#241e24"
    readonly property color field: c.surface_container_high ?? "#2f282f"
    readonly property color hover: c.surface_container_highest ?? "#3a333a"
    readonly property color text: c.on_surface ?? "#ebdfe8"
    readonly property color subtext: c.on_surface_variant ?? "#d0c3ce"
    readonly property color primary: c.primary ?? "#ebb5ed"
    readonly property color primaryInk: c.on_primary ?? "#48204d"
    readonly property color selected: c.secondary_container ?? "#534152"
    readonly property color selectedInk: c.on_secondary_container ?? "#f4dbf1"
    readonly property color error: c.error_container ?? "#93000a"
    readonly property color errorInk: c.on_error_container ?? "#ffdad6"
    // Over the wallpaper, which is dark or light like the rest.
    readonly property bool dark: c.surface === undefined || Qt.color(c.surface).hslLightness < 0.5
    readonly property color overlay: dark ? "#59000000" : "#40ffffff"

    function read(path, done) {
        const r = new XMLHttpRequest();
        r.onreadystatechange = () => {
            if (r.readyState === XMLHttpRequest.DONE) done(r.responseText ?? "");
        };
        r.open("GET", "file://" + path);
        r.send();
    }

    function load() {
        const uid = uids[user];
        if (uid === undefined) return;
        const dir = `/var/lib/liminal-os/login/${uid}`, asked = user;
        read(`${dir}/colors.json`, text => {
            if (asked !== root.user) return;
            let found = {};
            try { found = JSON.parse(text); } catch (e) {}
            const valid = found && typeof found.surface === "string";
            root.c = valid ? found : {};
            root.background = valid ? `file://${dir}/background.jpg` : root.fallback;
        });
    }

    onUserChanged: load()
    Component.onCompleted: read("/etc/passwd", text => {
        const ids = {};
        for (const line of text.split("\n")) {
            const f = line.split(":");
            if (/^\d+$/.test(f[2])) ids[f[0]] = f[2];
        }
        root.uids = ids;
        load();
    })
}
