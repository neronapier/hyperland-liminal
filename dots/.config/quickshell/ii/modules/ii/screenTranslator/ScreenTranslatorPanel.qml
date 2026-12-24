pragma ComponentBehavior: Bound

import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import Quickshell.Wayland

import qs.modules.common
import qs.modules.common.utils
import qs.modules.common.widgets
import qs.modules.settings.system as System
import qs.services

/**
 * The screen, still, with its texts translated in their place. They are read in this computer; only the text goes out,
 * to the same service as in the translator of the panel.
 */
PanelWindow {
    id: root

    signal dismiss

    visible: false
    color: picture.status === Image.Ready ? "black" : "transparent"
    WlrLayershell.namespace: "quickshell:regionSelector"
    WlrLayershell.layer: WlrLayer.Overlay
    // The password to install a language is written in another window
    WlrLayershell.keyboardFocus: job.busy ? WlrKeyboardFocus.None : WlrKeyboardFocus.Exclusive
    exclusionMode: ExclusionMode.Ignore
    anchors {
        left: true
        right: true
        top: true
        bottom: true
    }

    // One for each time: the one before may still be being deleted
    readonly property real started: Date.now()
    readonly property string screenshotPath: `${Directories.screenshotTemp}/translate-${screen.name}-${root.started}`
    Component.onDestruction: Quickshell.execDetached(["rm", "-f", "--", root.screenshotPath])

    /** `reading`, `ask`, `translating`, `done`, `same`, `empty`, `missing` or `failed`. */
    property string state: "reading"
    property var paragraphs: []
    property var translations: []
    property bool original: false
    property string language: "auto"
    property string missing: ""
    property var languages: []
    readonly property var missingLanguage: root.languages.find(l => l.code === root.missing) ?? null

    function name(code: string): string {
        return ({
            "auto": Translation.tr("Detect language"), "en": Translation.tr("English"), "es": Translation.tr("Spanish"),
            "ja": Translation.tr("Japanese"), "zh-CN": Translation.tr("Simplified Chinese"), "zh-TW": Translation.tr("Traditional Chinese"),
            "ko": Translation.tr("Korean"), "ru": Translation.tr("Russian"), "uk": Translation.tr("Ukrainian"), "ar": Translation.tr("Arabic"),
            "he": Translation.tr("Hebrew"), "hi": Translation.tr("Hindi"), "el": Translation.tr("Greek"), "fr": Translation.tr("French"),
            "de": Translation.tr("German"), "it": Translation.tr("Italian"), "pt": Translation.tr("Portuguese"), "nl": Translation.tr("Dutch"),
            "pl": Translation.tr("Polish"), "tr": Translation.tr("Turkish"), "sv": Translation.tr("Swedish"), "cs": Translation.tr("Czech"),
            "ro": Translation.tr("Romanian"), "hu": Translation.tr("Hungarian"), "vi": Translation.tr("Vietnamese"), "id": Translation.tr("Indonesian")
        })[code] ?? code;
    }

    function read(language: string) {
        root.language = language;
        root.original = false;
        root.translations = [];
        root.state = "reading";
        reader.exec(["liminal", "screen", "read", "--from", language, "--", root.screenshotPath]);
    }
    function translate() {
        if (!Config.options.language.translator.screenExplained) {
            root.state = "ask";
            return;
        }
        root.state = "translating";
        translator.stdinEnabled = true;
        translator.exec(["liminal", "screen", "translate", "--from", root.language, "--", Translation.translatorTarget]);
    }
    function choose(language: string) {
        picker.close();
        const found = root.languages.find(l => l.code === language);
        if (found && !found.installed) {
            root.missing = language;
            root.state = "missing";
        } else if (language !== root.language || root.state !== "done") {
            root.read(language);
        }
    }

    TempScreenshotProcess {
        running: true
        screen: root.screen
        screenshotPath: root.screenshotPath
        onExited: code => {
            root.visible = true;
            keys.forceActiveFocus();
            if (code === 0) root.read("auto");
            else root.state = "failed";
        }
    }

    Process {
        id: reader
        stdout: StdioCollector { id: found }
        onExited: code => {
            if (code !== 0) {
                root.state = "failed";
                return;
            }
            const read = JSON.parse(found.text);
            root.paragraphs = read.paragraphs;
            root.missing = read.missing ?? "";
            if (root.missing) root.state = "missing";
            else if (root.paragraphs.length === 0) root.state = "empty";
            else root.translate();
        }
    }
    Process {
        id: translator
        stdout: StdioCollector { id: translated }
        onStarted: {
            translator.write(JSON.stringify(root.paragraphs.map(p => p.text)));
            translator.stdinEnabled = false;
        }
        onExited: code => {
            if (code !== 0) {
                root.state = "offline";
                return;
            }
            root.translations = JSON.parse(translated.text);
            root.state = root.translations.some((t, i) => t !== root.paragraphs[i].text) ? "done" : "same";
        }
    }
    Process {
        id: languageList
        running: true
        command: ["liminal", "screen", "languages"]
        stdout: StdioCollector {
            onStreamFinished: root.languages = JSON.parse(text || "[]")
        }
    }
    System.PackageJob {
        id: job
        onDone: {
            languageList.running = true;
            root.read(root.missing);
        }
    }

    // Zoom and position
    property real scale: 1
    property real contentX: 0
    property real contentY: 0

    MouseArea {
        anchors.fill: parent
        clip: true
        cursorShape: pressed ? Qt.ClosedHandCursor : Qt.OpenHandCursor

        property real lastX: 0
        property real lastY: 0
        onPressed: mouse => {
            picker.close();
            lastX = mouse.x;
            lastY = mouse.y;
        }
        onPositionChanged: mouse => {
            if (!pressed) return;
            root.contentX += mouse.x - lastX;
            root.contentY += mouse.y - lastY;
            lastX = mouse.x;
            lastY = mouse.y;
        }
        onWheel: event => {
            const scale = Math.min(Math.max(1, root.scale * (event.angleDelta.y > 0 ? 1.1 : 1 / 1.1)), 5);
            // The point under the pointer stays there; at its size, everything goes back to its place
            root.contentX = scale === 1 ? 0 : event.x - (event.x - root.contentX) * scale / root.scale;
            root.contentY = scale === 1 ? 0 : event.y - (event.y - root.contentY) * scale / root.scale;
            root.scale = scale;
        }

        Item {
            width: parent.width
            height: parent.height
            x: root.contentX
            y: root.contentY
            scale: root.scale
            transformOrigin: Item.TopLeft

            Image { // Not a ScreencopyView: the first one captures this very window
                id: picture
                anchors.fill: parent
                cache: false
                source: root.visible ? `file://${root.screenshotPath}` : ""
            }
            ScreenTextOverlay {
                anchors.fill: parent
                visible: root.state === "done" && !root.original
                paragraphs: root.paragraphs
                translations: root.translations
                ratio: picture.sourceSize.width > 0 ? width / picture.sourceSize.width : 1
            }
        }
    }

    Rectangle {
        anchors.fill: parent
        color: Appearance.colors.colScrim
        visible: card.visible
        MouseArea {
            anchors.fill: parent
            hoverEnabled: true
        }
    }

    ScreenTranslatorCard {
        id: card
        LayoutMirroring.enabled: Translation.rightToLeft
        LayoutMirroring.childrenInherit: true
        anchors.centerIn: parent
        width: Math.min(460, root.width - 48)
        visible: icon !== ""
        onVisibleChanged: if (!visible) keys.forceActiveFocus()

        icon: ({ ask: "translate", offline: "cloud_off", failed: "error", empty: "search_off", missing: "language", same: "check" })[root.state] ?? ""
        title: ({
            ask: Translation.tr("Translate what is on the screen"),
            offline: Translation.tr("The translation service does not answer"),
            failed: Translation.tr("The screen could not be read"),
            empty: Translation.tr("No text found"),
            missing: Translation.tr("Language not installed: %1").arg(root.name(root.missing)),
            same: Translation.tr("There is nothing to translate")
        })[root.state] ?? ""
        text: ({
            offline: Translation.tr("Check the connection. The text has been read, but nothing has been translated."),
            failed: Translation.tr("Close it and try again."),
            empty: Translation.tr("If it is very small or very faint, enlarge it and open this again."),
            missing: job.failure || Translation.tr("Reading this language needs a file of %1 MB. It is downloaded once, and then it is read without a connection.").arg(root.missingLanguage?.megabytes ?? ""),
            same: Translation.tr("The text on the screen is already in your language.")
        })[root.state] ?? ""
        careful: root.state === "ask"
        failed: root.state === "missing" && job.failure !== ""
        facts: root.state !== "ask" ? [] : [
            { icon: "lock", title: Translation.tr("The picture stays here"), text: Translation.tr("The screen is read in this computer. The screenshot is not sent, and it is deleted when you close this.") },
            { icon: "cloud_upload", title: Translation.tr("The text is sent to Google"), text: Translation.tr("All the text that is read is sent, messages and private data included. Close what you do not want to send before translating.") }
        ]
        progress: job.busy ? job.percent / 100 : -1
        status: job.stage === "permission" ? Translation.tr("Waiting for permission…") : Translation.tr("Installing…")
        accept: ({
            ask: Translation.tr("Send and translate"), offline: Translation.tr("Try again"),
            missing: job.stale ? Translation.tr("Update and install") : Translation.tr("Install")
        })[root.state] ?? ""
        cancel: job.busy ? (job.cancellable ? Translation.tr("Cancel") : "") : root.state === "ask" ? Translation.tr("Cancel") : Translation.tr("Close")
        // The guess may be wrong, and there may also be text that can be read
        other: root.state === "missing" && root.paragraphs.length > 0 ? Translation.tr("Translate the rest") : ""
        onOthered: root.translate()
        onAccepted: {
            if (root.state === "ask") {
                Config.options.language.translator.screenExplained = true;
                root.translate();
            } else if (root.state === "offline") {
                root.translate();
            } else if (root.state === "missing" && root.missingLanguage) {
                job.install([root.missingLanguage.package], job.stale);
            }
        }
        onCancelled: job.busy ? job.cancel() : root.dismiss()
    }

    FocusScope {
        id: keys
        LayoutMirroring.enabled: Translation.rightToLeft
        LayoutMirroring.childrenInherit: true
        anchors.fill: parent
        focus: true
        Keys.onEscapePressed: {
            if (picker.visible) picker.close();
            else if (!job.busy) root.dismiss();
        }

        Row {
            visible: !card.visible
            anchors {
                horizontalCenter: parent.horizontalCenter
                bottom: parent.bottom
                bottomMargin: 16
            }
            spacing: 8

            Toolbar {
                spacing: 4

                RippleButton {
                    id: languageButton
                    Layout.fillHeight: true
                    implicitWidth: languageRow.implicitWidth + 28
                    buttonRadius: Appearance.rounding.full
                    toggled: picker.visible
                    colBackgroundToggled: Appearance.colors.colSecondaryContainer
                    colBackgroundToggledHover: Appearance.colors.colSecondaryContainerHover
                    Accessible.name: Translation.tr("Language of the screen: %1").arg(root.name(root.language))
                    onClicked: picker.visible ? picker.close() : picker.open()
                    contentItem: Item {
                        RowLayout {
                            id: languageRow
                            anchors.centerIn: parent
                            spacing: 8
                            StyledText {
                                text: root.name(root.language)
                                color: Appearance.colors.colOnSurfaceVariant
                            }
                            MaterialSymbol {
                                text: "arrow_forward"
                                iconSize: Appearance.font.pixelSize.larger
                                color: Appearance.colors.colSubtext
                            }
                            StyledText {
                                text: root.name(Translation.translatorTarget)
                                color: Appearance.colors.colOnSurfaceVariant
                            }
                        }
                    }
                }

                RowLayout {
                    visible: root.state !== "done"
                    Layout.leftMargin: 8
                    Layout.rightMargin: 12
                    spacing: 10
                    MaterialLoadingIndicator {
                        implicitSize: 32
                        loading: visible
                    }
                    StyledText {
                        id: progress
                        text: root.state === "reading" ? Translation.tr("Reading the screen…") : Translation.tr("Translating…")
                        color: Appearance.colors.colOnSurfaceVariant
                        onTextChanged: if (root.visible) Accessible.announce(progress.text)
                    }
                }

                IconToolbarButton {
                    visible: root.state === "done"
                    text: "visibility"
                    toggled: root.original
                    onClicked: root.original = !root.original
                    StyledToolTip { text: root.original ? Translation.tr("Show the translation") : Translation.tr("Show the original") }
                }
                IconToolbarButton {
                    id: copy
                    property bool copied: false
                    visible: root.state === "done"
                    text: copy.copied ? "check" : "content_copy"
                    onClicked: {
                        Quickshell.clipboardText = (root.original ? root.paragraphs.map(p => p.text) : root.translations).join("\n");
                        copy.copied = true;
                        copiedTimer.restart();
                    }
                    Timer {
                        id: copiedTimer
                        interval: 1500
                        onTriggered: copy.copied = false
                    }
                    StyledToolTip { text: copy.copied ? Translation.tr("Copied") : Translation.tr("Copy all the text") }
                }

                RowLayout {
                    visible: root.state === "done"
                    Layout.leftMargin: 4
                    Layout.rightMargin: 12
                    spacing: 6
                    MaterialSymbol {
                        text: "cloud_upload"
                        iconSize: Appearance.font.pixelSize.larger
                        color: Appearance.colors.colSubtext
                    }
                    StyledText {
                        text: Translation.tr("The text went to Google; the picture did not")
                        font.pixelSize: Appearance.font.pixelSize.smaller
                        color: Appearance.colors.colSubtext
                    }
                }
            }

            ToolbarPairedFab {
                iconText: "close"
                onClicked: root.dismiss()
                StyledToolTip { text: Translation.tr("Close") }
            }
        }

        ScreenTranslatorLanguages {
            id: picker
            anchors {
                horizontalCenter: parent.horizontalCenter
                bottom: parent.bottom
                bottomMargin: 16 + 56 + 8
            }
            height: Math.min(implicitHeight, root.height - 120)
            languages: root.languages
            current: root.language
            nameOf: root.name
            onChosen: code => root.choose(code)
            onClosed: languageButton.forceActiveFocus()
        }
    }
}
