pragma Singleton

import QtQuick
import Quickshell
import Quickshell.Io
import qs.modules.common

Singleton {
    id: root

    property var translations: ({})
    property var generatedTranslations: ({})
    property var availableLanguages: ["en_US"]
    property var availableGeneratedLanguages: []
    property var allAvailableLanguages: {
        const combined = new Set([...root.availableLanguages, ...root.availableGeneratedLanguages]);
        return Array.from(combined).sort();
    }
    property bool isScanning: scanLanguagesProcess.running
    property bool isLoading: false
    // False until the texts are there: what waits for it is never seen in English for an instant
    property bool ready: false
    Timer {
        running: !root.ready
        interval: 6000 // Only if something fails: from a USB drive the first reading takes more than a second
        onTriggered: root.ready = true
    }
    property string translationKeepSuffix: "/*keep*/"
    property string translationsDir: Quickshell.shellPath("translations")
    property string generatedTranslationsDir: Directories.shellConfig + "/translations"

    property string languageCode: {
        var configLang = Config?.options.language.ui ?? "auto";

        if (configLang !== "auto")
            return configLang;

        const name = Qt.locale().name;
        return root.variantOf(name) ?? name;
    }
    /** Spanish and English come with the interface; the rest is automatic and no native speaker has gone over it. */
    readonly property bool automatic: !["es", "en"].includes(root.languageCode.split("_")[0]) && Object.keys(root.translations).length > 0

    /** What the translators translate into, as `trans` calls it: the language chosen in the panel, or that of the interface. */
    readonly property string translatorTarget: {
        const chosen = Config.options.language.translator.targetLanguage;
        return chosen === "auto" ? root.languageCode.replace("_", "-").replace(/^(?!zh)(\w+)-.*/, "$1") : chosen;
    }

    /** Hebrew. What is mirrored with it is in `LayoutMirror` and `Mirror`. */
    readonly property bool rightToLeft: Qt.locale(root.languageCode).textDirection === Qt.RightToLeft

    /** For dates and days. The formats of the system, unless they are in another language than the one chosen for the interface. */
    readonly property var locale: {
        const system = Qt.locale();
        const chosen = Config?.options.language.ui ?? "auto";
        const word = l => l.monthName(0, Locale.LongFormat);
        const own = Qt.locale(root.languageCode);
        return chosen === "auto" || word(system) === word(own) ? system : own;
    }

    /** The texts that serve a locale: its own, else another variant of the same language (es_ES, es_PE... -> es_MX). */
    function variantOf(name) {
        if (root.availableLanguages.includes(name)) return name;
        const lang = name.split("_")[0] + "_";
        return root.availableLanguages.find(l => l.startsWith(lang));
    }
    /** "Deutsch": each language in its own words, for those who cannot read the current one. */
    function nameOf(code) {
        const name = Qt.locale(code).nativeLanguageName || code;
        return name.charAt(0).toUpperCase() + name.slice(1);
    }

    TranslationScanner {
        id: scanLanguagesProcess
        translationsDir: root.translationsDir
        onLanguagesScanned: (languages) => {
            root.availableLanguages = [...languages];
            if (translationFileView.loaded) // The language was right from the start
                root.ready = true;
        }
    }

    TranslationScanner {
        id: scanGeneratedLanguagesProcess
        translationsDir: root.generatedTranslationsDir
        onLanguagesScanned: (languages) => {
            root.availableGeneratedLanguages = [...languages];
        }
    }

    onLanguageCodeChanged: {
        print("[Translation] Language changed to", root.languageCode);
        translationFileView.languageCode = root.languageCode;
        generatedTranslationFileView.languageCode = root.languageCode;
        translationFileView.reread();
        generatedTranslationFileView.reread();
    }

    TranslationReader {
        id: translationFileView
        translationsDir: root.translationsDir
        languageCode: root.languageCode
        onContentLoaded: (data) => {
            root.translations = data;
            root.isLoading = false;
            if (!root.isScanning)
                root.ready = true;
        }
    }

    TranslationReader {
        id: generatedTranslationFileView
        translationsDir: root.generatedTranslationsDir
        languageCode: root.languageCode
        onContentLoaded: (data) => {
            root.generatedTranslations = data;
            root.isLoading = false;
        }
    }

    function tr(text) {
        // Special cases
        if (!text) return "";
        var key = text.toString();
        if (root.isLoading || (!root?.translations?.hasOwnProperty(key) && !root?.generatedTranslations?.hasOwnProperty(key))) {
            // The files have the texts without the spaces around them.
            const inner = key.trim();
            return inner === key || inner === "" ? key : key.replace(inner, () => root.tr(inner));
        }
        
        // Normal cases
        var translation = root.translations[key] || root.generatedTranslations[key] || key;
        // print(key, "-> [", root.translations[key], root.generatedTranslations[key], key, "] ->", translation);
        if (translation.endsWith(root.translationKeepSuffix)) {
            translation = translation.substring(0, translation.length - root.translationKeepSuffix.length).trim();
        }
        return translation;
    }

    component TranslationScanner: Process {
        id: translationScanner
        required property string translationsDir
        signal languagesScanned(var languages)

        command: ["find", translationScanner.translationsDir, "-name", "*.json", "-printf", "%f\\n"]
        running: true

        stdout: StdioCollector {
            id: languagesCollector
            onStreamFinished: {
                const output = languagesCollector.text;
                const files = output.trim().split('\n').map(f => f.trim().replace(/\.json$/, ""));
                translationScanner.languagesScanned(files);
            }
        }

        onExited: (exitCode, exitStatus) => {
            if (exitCode !== 0) {
                translationScanner.languagesScanned(["en_US"]);
            }
        }
    }

    component TranslationReader: FileView {
        id: translationReader
        required property string translationsDir
        property string languageCode: root.languageCode
        signal contentLoaded(var data)

        function reread() { // Proper reload in case the file was incorrect before
            translationReader.path = "";
            translationReader.path = `${translationReader.translationsDir}/${translationReader.languageCode}.json`;
            translationReader.reload();
        }
        path: ""

        onLoaded: {
            var textContent = "";
            try {
                textContent = text();
                var jsonData = JSON.parse(textContent);
                translationReader.contentLoaded(jsonData);
            } catch (e) {
                console.log("[Translation] Failed to load translations:", e);
                translationReader.contentLoaded({});
            }
        }
        onLoadFailed: error => {
            translationReader.contentLoaded({});
        }
    }
}
