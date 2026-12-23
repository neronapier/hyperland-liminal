import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.instalador

RowLayout {
    id: root

    readonly property bool liminal: SystemInfo.distroId === "liminal"

    spacing: 36

    Picture {
        Layout.fillHeight: true
        Layout.preferredWidth: 344
        radius: Appearance.rounding.normal
        source: Look.picture(Look.familyInUse ?? Look.families[0], Appearance.m3colors.darkmode)
    }
    ColumnLayout {
        Layout.fillWidth: true
        spacing: 0

        Item { Layout.fillHeight: true }
        CustomIcon {
            Layout.leftMargin: root.liminal ? -10 : -7 // The drawing starts inside its square
            width: 56
            height: 56
            source: root.liminal ? "liminal-symbolic" : "umbra-symbolic"
            colorize: true
            color: Appearance.colors.colPrimary
        }
        PageTitle {
            Layout.fillWidth: true
            Layout.topMargin: 20
            text: root.liminal ? Translation.tr("Welcome to Liminal OS") : Translation.tr("Welcome to Umbra")
            font.pixelSize: 30
        }
        Lead {
            Layout.topMargin: 10
            lineHeight: 1.25
            text: Translation.tr("Your desktop is ready. Choose how it looks and where the bar goes, and take a look at the shortcuts you will use the most.")
        }
        StyledText {
            Layout.topMargin: 28
            visible: language.visible
            text: Translation.tr("Language")
            color: Appearance.colors.colOnSurface
        }
        Choice { // The installer of Liminal OS has already asked for it
            id: language
            Layout.topMargin: 8
            Layout.fillWidth: true
            Layout.maximumWidth: 360
            visible: !root.liminal
            symbol: "translate"
            value: Config.options.language.ui
            options: [
                { key: "auto", name: Translation.tr("The one of the system") },
                ...Translation.allAvailableLanguages.map(code => {
                    const locale = Qt.locale(code), name = locale.nativeLanguageName || code;
                    return { key: code, name: name.charAt(0).toUpperCase() + name.slice(1), detail: locale.nativeTerritoryName };
                })
            ]
            onChosen: key => Config.options.language.ui = key
        }
        Item { Layout.fillHeight: true }
    }
}
