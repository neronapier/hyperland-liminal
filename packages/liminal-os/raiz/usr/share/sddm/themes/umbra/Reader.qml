import QtQuick
import QtTextToSpeech

// The voice of the screen reader. In its own file: without the reader, the engine is neither loaded nor started.
TextToSpeech {
    /** Another language would be read as noise. */
    property bool understood: false
    engine: "speechd"
    Component.onCompleted: {
        const own = Qt.locale().name, language = own.split("_")[0], all = availableLocales();
        const near = [own, `${language}_419`].map(n => all.find(l => l.name === n)).find(l => l) ?? all.find(l => l.name.startsWith(`${language}_`));
        if (!near) return;
        locale = near;
        understood = true;
    }
}
