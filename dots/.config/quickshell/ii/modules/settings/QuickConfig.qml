import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Widgets
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Appearance")

    component Mode: SettingButton {
        property bool dark: false
        Layout.fillWidth: true
        Layout.preferredWidth: 1
        implicitHeight: 48
        buttonRadius: Appearance.rounding.small
        primary: Appearance.m3colors.darkmode === dark
        symbol: dark ? "dark_mode" : "light_mode"
        buttonText: dark ? Translation.tr("Dark") : Translation.tr("Light")
        Accessible.role: Accessible.RadioButton
        Accessible.checkable: true
        Accessible.checked: primary
        onClicked: Quickshell.execDetached(["liminal", "wallpaper", "--mode", dark ? "dark" : "light", "--noswitch"])
    }

    SettingGroup {
        section: "wallpaper"
        ClippingRectangle {
            Layout.fillWidth: true
            implicitHeight: 210
            radius: Appearance.rounding.small
            color: Appearance.colors.colSurfaceContainerLow
            StyledImage {
                readonly property string path: Config.options.background.wallpaperPath
                anchors.fill: parent
                fillMode: Image.PreserveAspectCrop
                cache: false
                // Of a video, one of its pictures
                source: /\.(jpe?g|png|webp|avif|bmp|gif|svg|jxl|tiff?)$/i.test(path) ? path : Config.options.background.thumbnailPath
            }
        }
        RowLayout {
            Layout.fillWidth: true
            Layout.topMargin: 4
            Layout.bottomMargin: 4
            spacing: 4
            Mode {}
            Mode { dark: true }
        }
        SettingRow {
            icon: "wallpaper"
            title: Translation.tr("Wallpaper")
            subtitle: Translation.tr("Also with Ctrl + Super + T")
            SettingButton {
                buttonText: Translation.tr("Change…")
                Accessible.name: Translation.tr("Change wallpaper")
                onClicked: Quickshell.execDetached(["qs", "-p", Quickshell.shellPath("shell.qml"), "ipc", "call", "wallpaperSelector", "toggle"])
            }
        }
    }

    SettingGroup {
        section: "colors"
        title: Translation.tr("Colors")
        SettingChoice {
            icon: "palette"
            title: Translation.tr("Color style")
            subtitle: Translation.tr("How the colors are taken from the wallpaper")
            value: Config.options.appearance.palette.type
            options: [
                { value: "auto", name: Translation.tr("Automatic") },
                { value: "scheme-tonal-spot", name: Translation.tr("Tonal Spot") },
                { value: "scheme-neutral", name: Translation.tr("Neutral") },
                { value: "scheme-monochrome", name: Translation.tr("Monochrome") },
                { value: "scheme-content", name: Translation.tr("Content") },
                { value: "scheme-fidelity", name: Translation.tr("Fidelity") },
                { value: "scheme-expressive", name: Translation.tr("Expressive") },
                { value: "scheme-rainbow", name: Translation.tr("Rainbow") },
                { value: "scheme-fruit-salad", name: Translation.tr("Fruit Salad") }
            ]
            onPicked: value => {
                Config.options.appearance.palette.type = value;
                recolor.restart();
            }
            // Once the choice is in the file, which is where it is read from
            Timer {
                id: recolor
                interval: 200
                onTriggered: Quickshell.execDetached(["liminal", "wallpaper", "--noswitch"])
            }
        }
        SettingSwitch {
            icon: "ev_shadow"
            title: Translation.tr("Transparency")
            subtitle: Translation.tr("The wallpaper can be guessed behind the bar and the panels")
            checked: Config.options.appearance.transparency.enable
            onChanged: on => Config.options.appearance.transparency.enable = on
        }
    }

    SettingGroup {
        section: "screen"
        title: Translation.tr("Screen")
        SettingChoice {
            icon: "rounded_corner"
            title: Translation.tr("Round the corners of the screen")
            choiceWidth: 270
            value: Config.options.appearance.fakeScreenRounding
            options: [
                { value: 0, name: Translation.tr("Never") },
                { value: 1, name: Translation.tr("Always") },
                { value: 2, name: Translation.tr("When not fullscreen") }
            ]
            onPicked: value => Config.options.appearance.fakeScreenRounding = value
        }
    }
}
