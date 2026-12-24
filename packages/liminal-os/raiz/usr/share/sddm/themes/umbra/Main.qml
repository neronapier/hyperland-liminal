import QtQuick
import QtQuick.Controls.Basic
import QtQuick.Layouts

FocusScope {
    id: root
    width: 1600
    height: 900
    focus: true
    LayoutMirroring.enabled: words.rightToLeft
    LayoutMirroring.childrenInherit: true

    property int user: 0
    property int session: 0
    property int layout: 0
    property var users: []
    property var sessions: []
    property var layouts: []
    property bool busy: false
    property bool failed: false
    property bool caps: false
    readonly property bool compact: width < 1100

    Theme {
        id: look
        rightToLeft: words.rightToLeft
        user: root.users[root.user]?.login ?? ""
        fallback: Qt.resolvedUrl(config.background || "fondo.jpg")
    }
    Strings { id: words }

    // Models of SDDM, as plain lists.
    Instantiator {
        model: userModel
        delegate: QtObject {
            required property string name
            required property string realName
        }
        onObjectAdded: (i, o) => {
            root.users = [...root.users, { login: o.name, name: o.realName || o.name, detail: o.realName && o.realName !== o.name ? o.name : "" }];
            if (o.name === userModel.lastUser) root.user = i;
        }
    }
    Instantiator {
        model: sessionModel
        delegate: QtObject {
            required property string name
            required property string file
        }
        onObjectAdded: (i, o) => {
            const add = () => root.sessions = [...root.sessions, { index: i, name: o.name }].sort((a, b) => a.index - b.index);
            if (i === sessionModel.lastIndex) root.session = i;
            if (o.file.split("/").pop().startsWith("plasma")) {
                // Umbra uses parts of Plasma: without its desktop, that session is an empty screen.
                look.read("/usr/share/plasma/shells/org.kde.plasma.desktop/metadata.json", text => { if (text) add(); });
            } else if (!o.file.includes("uwsm")) {
                add();
            }
        }
    }

    // SDDM cannot change the layout on Wayland: greeter.lua reads the chosen one from this file.
    readonly property var common: ({
        latam: "Español (Latinoamérica)", es: "Español (España)", us: "English (US)", gb: "English (UK)", br: "Português (Brasil)",
        pt: "Português (Portugal)", fr: "Français", de: "Deutsch", it: "Italiano", ca: "Français (Canada)"
    })
    function setLayout(i) {
        layout = i;
        const r = new XMLHttpRequest();
        r.open("PUT", "file:///run/liminal-greeter/layout");
        r.send(layouts[i].code);
        password.forceActiveFocus();
    }

    Component.onCompleted: {
        look.read("/etc/vconsole.conf", text => {
            const own = text.match(/^XKBLAYOUT="?([a-z,]+)"?/m)?.[1];
            if (own) offerLayouts(own);
            else look.read("/etc/X11/xorg.conf.d/00-keyboard.conf", x11 => offerLayouts(x11.match(/"XkbLayout"\s+"([a-z,]+)"/i)?.[1] ?? "us"));
        });
        password.forceActiveFocus();
        look.read("/var/lib/sddm/liminal-reader", text => { if (text === "on" && primaryScreen) remembered.start(); });
    }
    Timer { id: remembered; interval: 500; onTriggered: root.reading = true } // Once the screen is painted: starting the voice stops it

    function offerLayouts(installed) {
        const own = installed.split(",");
        const codes = [...own, ...Object.keys(common).filter(c => !own.includes(c))];
        root.layouts = codes.map(c => ({ code: c, name: common[c] ?? c, detail: "" }));
        // The file may keep the one chosen before the last session.
        setLayout(0);
    }

    // The screen reader. It says what has the focus and what happens, never what is typed. The choice is kept for the next
    // time in the folder of SDDM: whoever needs it cannot look for the button every day.
    readonly property string readerFile: "file:///var/lib/sddm/liminal-reader"
    property bool reading: false
    property bool mute: false
    property string news: "" // Goes before whatever is said next
    function say(text) {
        if (reading && voice.item) voice.item.say(news ? `${news}. ${text}` : text);
        news = "";
    }
    function sayFocus() {
        const item = root.Window.window?.activeFocusItem;
        if (item === password) say(`${users[user]?.name ?? ""}. ${words.field.arg(words.password)}`);
        else if (item?.spoken) say(words.button.arg(item.spoken));
    }
    function sayItem(items, i) {
        if (items[i]) say(words.option.arg(items[i].name).arg(i + 1).arg(items.length));
    }
    function setReader(on) {
        if (!primaryScreen) return;
        password.forceActiveFocus();
        mute = false;
        if (!on) {
            news = "";
            say(words.readerOff);
        }
        reading = on;
        const r = new XMLHttpRequest();
        r.open("PUT", readerFile);
        r.send(on ? "on" : "off");
    }
    function greet() {
        news = words.readerOn;
        say(`${users[user]?.name ?? ""}. ${words.field.arg(words.password)}. ${words.layout}: ${layouts[layout]?.name ?? ""}. ${words.help}`);
    }
    Loader {
        id: voice
        active: false
        source: "Reader.qml"
        onLoaded: {
            if (item.understood) root.greet();
            else root.mute = true;
        }
        onStatusChanged: if (status === Loader.Error) root.mute = true
    }
    onReadingChanged: {
        if (reading && voice.item) greet();
        else if (reading) voice.active = true;
    }
    Connections {
        target: voice.item
        function onErrorOccurred() { root.mute = root.reading; }
    }
    Connections {
        target: root.Window.window
        function onActiveFocusItemChanged() { root.sayFocus(); }
    }
    Shortcut { // The one of the desktop
        sequences: ["Ctrl+Meta+Return", "Ctrl+Meta+Enter"]
        context: Qt.ApplicationShortcut
        onActivated: root.setReader(!root.reading)
    }
    onCapsChanged: if (caps) say(words.caps)

    function login() {
        if (busy || !users[user]) return;
        say(words.checking);
        busy = true;
        failed = false;
        sddm.login(users[user].login, password.text, session);
    }
    Connections {
        target: sddm
        function onLoginFailed() {
            if (!root.busy) return; // SDDM says it twice
            root.news = words.wrong;
            root.failed = true;
            root.busy = false;
            password.text = "";
            password.forceActiveFocus();
            if (root.news) root.sayFocus();
            shake.restart();
        }
        function onLoginSucceeded() { cover.opacity = 1; }
    }

    // What the boot animation leaves: the change to the wallpaper is a fade, not a jump.
    Rectangle { anchors.fill: parent; color: "#14151f" }
    Image {
        id: picture
        anchors.fill: parent
        source: look.background
        asynchronous: true
        retainWhileLoading: true
        fillMode: Image.PreserveAspectCrop
        smooth: true
        opacity: status === Image.Ready ? 1 : 0
        onStatusChanged: if (status === Image.Error && source != look.fallback) look.background = look.fallback
        Behavior on opacity { NumberAnimation { duration: 350; easing.type: Easing.OutCubic } }
    }
    Rectangle { anchors.fill: parent; color: look.overlay; opacity: picture.opacity }
    MouseArea { anchors.fill: parent; onPressed: password.forceActiveFocus() }

    Column {
        id: clock
        visible: primaryScreen
        anchors { horizontalCenter: parent.horizontalCenter; top: parent.top; topMargin: root.height * 0.2 }
        property date now: new Date()
        Timer { interval: 1000; running: true; repeat: true; onTriggered: clock.now = new Date() }
        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            text: Qt.formatTime(clock.now, "HH:mm")
            color: look.text
            font { family: "Google Sans Flex"; pixelSize: Math.min(152, root.height * 0.17); weight: Font.Medium }
        }
        Text {
            anchors.horizontalCenter: parent.horizontalCenter
            readonly property string date: clock.now.toLocaleDateString(Qt.locale(), words.dateFormat)
            text: date.charAt(0).toUpperCase() + date.slice(1)
            color: look.text
            font { family: "Google Sans Flex"; pixelSize: 22 }
        }
    }

    // What has to be said about the password.
    Rectangle {
        visible: primaryScreen
        anchors { horizontalCenter: center.horizontalCenter; bottom: center.top; bottomMargin: 14 }
        width: note.implicitWidth + 36
        height: 36
        radius: 18
        color: root.failed ? look.error : look.surface
        opacity: root.failed || root.caps || root.mute ? 1 : 0
        Behavior on opacity { NumberAnimation { duration: 120 } }
        Row {
            id: note
            anchors.centerIn: parent
            spacing: 6
            readonly property color ink: root.failed ? look.errorInk : look.text
            Icon { anchors.verticalCenter: parent.verticalCenter; size: 18; text: root.failed ? "error" : root.caps ? "keyboard_capslock" : "volume_off"; color: note.ink }
            Text {
                anchors.verticalCenter: parent.verticalCenter
                text: root.failed ? words.wrong : root.caps ? words.caps : words.mute
                color: note.ink
                font { family: "Google Sans Flex"; pixelSize: 14 }
            }
        }
    }

    Island {
        id: center
        visible: primaryScreen
        theme: look
        anchors { horizontalCenter: parent.horizontalCenter; bottom: parent.bottom; bottomMargin: 20 }
        transform: Translate { id: moved }
        SequentialAnimation {
            id: shake
            NumberAnimation { target: moved; property: "x"; to: -12; duration: 50 }
            NumberAnimation { target: moved; property: "x"; to: 10; duration: 60 }
            NumberAnimation { target: moved; property: "x"; to: -6; duration: 60 }
            NumberAnimation { target: moved; property: "x"; to: 0; duration: 80; easing.type: Easing.OutCubic }
        }
        TextField {
            id: password
            Layout.fillHeight: true
            implicitWidth: root.compact ? 180 : 240
            focus: true
            enabled: !root.busy
            echoMode: TextInput.Password
            passwordCharacter: "●"
            passwordMaskDelay: 0
            inputMethodHints: Qt.ImhSensitiveData | Qt.ImhNoPredictiveText
            leftPadding: 16
            rightPadding: 16
            horizontalAlignment: TextInput.AlignLeft // Set, or the caret would not follow the mirror
            verticalAlignment: TextInput.AlignVCenter
            placeholderText: root.busy ? words.checking : words.password
            placeholderTextColor: look.subtext
            color: look.text
            selectionColor: look.selected
            selectedTextColor: look.selectedInk
            font { family: "Google Sans Flex"; pixelSize: 15; letterSpacing: text.length > 0 ? 2 : 0 }
            background: Rectangle {
                radius: height / 2
                color: look.field
                border { width: password.activeFocus ? 2 : 0; color: look.primary }
            }
            onTextEdited: root.failed = false
            Keys.onPressed: event => {
                // On a slow computer a short press can count as a held key
                if (event.isAutoRepeat && event.text >= " " && event.key !== Qt.Key_Delete) event.accepted = true;
                if (event.key === Qt.Key_Return || event.key === Qt.Key_Enter) {
                    root.login();
                    event.accepted = true;
                } else if (event.key === Qt.Key_Escape) {
                    text = "";
                    root.say(words.cleared);
                    event.accepted = true;
                } else if (event.modifiers & (Qt.MetaModifier | Qt.AltModifier)) {
                    event.accepted = true;
                } else if (event.key === Qt.Key_CapsLock) {
                    root.caps = false;
                } else if (event.text.length === 1 && event.text.toLowerCase() !== event.text.toUpperCase()) {
                    // SDDM does not know the state of the key on Wayland: the letters give it away.
                    root.caps = (event.text !== event.text.toLowerCase()) !== !!(event.modifiers & Qt.ShiftModifier);
                }
            }
        }
        IslandButton {
            theme: look
            main: true
            symbol: words.rightToLeft ? "arrow_left_alt" : "arrow_right_alt"
            tip: words.login
            enabled: !root.busy
            onClicked: root.login()
        }
    }

    Island {
        visible: primaryScreen
        theme: look
        anchors { right: center.left; rightMargin: 10; bottom: center.bottom }
        IslandButton {
            theme: look
            symbol: "account_circle"
            text: root.compact ? "" : label
            label: root.users[root.user]?.name ?? ""
            tip: words.user
            enabled: root.users.length > 1
            active: usersMenu.visible
            onClicked: usersMenu.open()
            Choices {
                id: usersMenu
                theme: look
                items: root.users
                current: root.user
                onChosen: i => {
                    root.user = i;
                    root.failed = false;
                    password.text = "";
                }
                onReached: i => root.sayItem(items, i)
                onClosed: password.forceActiveFocus()
            }
        }
        IslandButton {
            theme: look
            symbol: "keyboard_alt"
            text: root.layouts[root.layout]?.code ?? ""
            label: root.layouts[root.layout]?.name ?? ""
            tip: words.layout
            active: layoutsMenu.visible
            onClicked: layoutsMenu.open()
            Choices {
                id: layoutsMenu
                theme: look
                items: root.layouts
                current: root.layout
                onChosen: i => {
                    root.news = words.chosen.arg(root.layouts[i].name);
                    root.setLayout(i);
                }
                onReached: i => root.sayItem(items, i)
                onClosed: password.forceActiveFocus()
            }
        }
    }

    Island {
        visible: primaryScreen
        theme: look
        anchors { left: center.right; leftMargin: 10; bottom: center.bottom }
        IslandButton {
            theme: look
            visible: root.sessions.length > 1
            symbol: "desktop_windows"
            tip: words.session
            active: sessionsMenu.visible
            onClicked: sessionsMenu.open()
            Choices {
                id: sessionsMenu
                theme: look
                items: root.sessions
                current: root.sessions.findIndex(s => s.index === root.session)
                onChosen: i => {
                    root.session = root.sessions[i].index;
                    root.news = words.chosen.arg(root.sessions[i].name);
                }
                onReached: i => root.sayItem(items, i)
                onClosed: password.forceActiveFocus()
            }
        }
        IslandButton {
            theme: look
            symbol: "record_voice_over"
            tip: words.reader
            active: root.reading
            onClicked: root.setReader(!root.reading)
        }
        IslandButton { theme: look; visible: sddm.canSuspend; symbol: "dark_mode"; tip: words.suspend; onClicked: sddm.suspend() }
        IslandButton { theme: look; visible: sddm.canReboot; symbol: "restart_alt"; tip: words.reboot; onClicked: sddm.reboot() }
        IslandButton { theme: look; visible: sddm.canPowerOff; symbol: "power_settings_new"; tip: words.poweroff; onClicked: sddm.powerOff() }
    }

    // While the desktop starts.
    Rectangle {
        id: cover
        anchors.fill: parent
        color: "#14151f"
        opacity: 0
        Behavior on opacity { NumberAnimation { duration: 180 } }
    }
}
