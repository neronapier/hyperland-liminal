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

    readonly property color surface: c.surface_container ?? "#271d1a"
    readonly property color field: c.surface_container_high ?? "#322824"
    readonly property color hover: c.surface_container_highest ?? "#3d322f"
    readonly property color text: c.on_surface ?? "#f1dfd9"
    readonly property color subtext: c.on_surface_variant ?? "#d8c2bb"
    readonly property color primary: c.primary ?? "#ffb59b"
    readonly property color primaryInk: c.on_primary ?? "#55200a"
    readonly property color selected: c.secondary_container ?? "#5d4036"
    readonly property color selectedInk: c.on_secondary_container ?? "#ffdbcf"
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

    // What a user leaves may be of any size, and this screen is everybody's.
    function readSmall(path, done) {
        const r = new XMLHttpRequest();
        r.onreadystatechange = () => {
            if (r.readyState !== XMLHttpRequest.DONE) return;
            const size = Number(r.getResponseHeader("Content-Length"));
            if (size > 0 && size < 65536) read(path, done);
            else done("");
        };
        r.open("HEAD", "file://" + path);
        r.send();
    }

    function load() {
        const uid = uids[user];
        if (uid === undefined) return;
        const dir = `/var/lib/liminal-os/login/${uid}`, asked = user;
        readSmall(`${dir}/colors.json`, text => {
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
