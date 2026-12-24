import QtQuick
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Panels and lock")

    SettingGroup {
        section: "dock"
        title: Translation.tr("Dock")
        SettingSwitch {
            icon: "call_to_action"
            title: Translation.tr("Show the dock")
            subtitle: Translation.tr("Your applications, at the bottom of the screen")
            checked: Config.options.dock.enable
            onChanged: on => Config.options.dock.enable = on
        }
        SettingSwitch {
            enabled: Config.options.dock.enable
            icon: "keep"
            title: Translation.tr("Always in sight when starting")
            subtitle: Translation.tr("Then it can be let go with its pin")
            checked: Config.options.dock.pinnedOnStartup
            onChanged: on => Config.options.dock.pinnedOnStartup = on
        }
        SettingSwitch {
            enabled: Config.options.dock.enable
            icon: "highlight_mouse_cursor"
            title: Translation.tr("Hover to reveal")
            subtitle: Translation.tr("Off, it only comes out when there is no window in use")
            checked: Config.options.dock.hoverToReveal
            onChanged: on => Config.options.dock.hoverToReveal = on
        }
        SettingSwitch {
            enabled: Config.options.dock.enable
            icon: "colors"
            title: Translation.tr("Dock icons in the colors of the wallpaper")
            checked: Config.options.dock.monochromeIcons
            onChanged: on => Config.options.dock.monochromeIcons = on
        }
    }

    SettingGroup {
        id: side
        readonly property var toggles: Config.options.sidebar.quickToggles
        readonly property var sliders: Config.options.sidebar.quickSliders
        section: "sidebars"
        title: Translation.tr("Side panels")
        SettingSwitch {
            icon: "translate"
            title: Translation.tr("Translator in the left panel")
            checked: Config.options.sidebar.translator.enable
            onChanged: on => Config.options.sidebar.translator.enable = on
        }
        SettingChoice {
            icon: "toggle_on"
            title: Translation.tr("Buttons of the right panel")
            choiceWidth: 260
            value: side.toggles.style
            options: [
                { value: "android", name: Translation.tr("Large, to your liking") },
                { value: "classic", name: Translation.tr("Small, in a row") }
            ]
            onPicked: value => side.toggles.style = value
        }
        SettingSlider {
            enabled: side.toggles.style === "android"
            icon: "view_column"
            title: Translation.tr("Columns of buttons")
            from: 1
            to: 8
            stepSize: 1
            format: v => `${Math.round(v)}`
            value: side.toggles.android.columns
            onPicked: v => side.toggles.android.columns = Math.round(v)
        }
        SettingSwitch {
            icon: "sliders"
            title: Translation.tr("Sliders in the right panel")
            checked: side.sliders.enable
            onChanged: on => side.sliders.enable = on
        }
        SettingSwitch {
            enabled: side.sliders.enable
            icon: "brightness_6"
            title: Translation.tr("Brightness slider")
            checked: side.sliders.showBrightness
            onChanged: on => side.sliders.showBrightness = on
        }
        SettingSwitch {
            enabled: side.sliders.enable
            icon: "volume_up"
            title: Translation.tr("Volume slider")
            checked: side.sliders.showVolume
            onChanged: on => side.sliders.showVolume = on
        }
        SettingSwitch {
            enabled: side.sliders.enable
            icon: "mic"
            title: Translation.tr("Microphone slider")
            checked: side.sliders.showMic
            onChanged: on => side.sliders.showMic = on
        }
    }

    SettingGroup {
        id: corners
        readonly property var open: Config.options.sidebar.cornerOpen
        section: "corners"
        title: Translation.tr("Corners of the screen")
        SettingSwitch {
            icon: "position_top_right"
            title: Translation.tr("Open the side panels from the corners")
            subtitle: Translation.tr("The left one from the left corner and the right one from the right corner")
            checked: corners.open.enable
            onChanged: on => corners.open.enable = on
        }
        SettingSwitch {
            enabled: corners.open.enable
            icon: "highlight_mouse_cursor"
            title: Translation.tr("Without a click")
            subtitle: Translation.tr("Moving the pointer close is enough")
            checked: corners.open.clickless
            onChanged: on => corners.open.clickless = on
        }
        SettingSwitch {
            enabled: corners.open.enable
            icon: "vertical_align_bottom"
            title: Translation.tr("Use the bottom corners")
            subtitle: Translation.tr("Instead of the top ones")
            checked: corners.open.bottom
            onChanged: on => corners.open.bottom = on
        }
        SettingSwitch {
            enabled: corners.open.enable
            icon: "swap_vert"
            title: Translation.tr("Brightness and volume with the wheel")
            subtitle: Translation.tr("Brightness in the left corner and volume in the right one")
            checked: corners.open.valueScroll
            onChanged: on => corners.open.valueScroll = on
        }
    }

    SettingGroup {
        id: overview
        readonly property var view: Config.options.overview
        section: "overview"
        title: Translation.tr("Overview")
        SettingSwitch {
            icon: "overview_key"
            title: Translation.tr("Show the workspaces when searching")
            subtitle: Translation.tr("With their windows, below the search box that opens with Super")
            checked: overview.view.enable
            onChanged: on => overview.view.enable = on
        }
        SettingSlider {
            enabled: overview.view.enable
            icon: "splitscreen_bottom"
            title: Translation.tr("Rows")
            from: 1
            to: 20
            stepSize: 1
            format: v => `${Math.round(v)}`
            value: overview.view.rows
            onPicked: v => overview.view.rows = Math.round(v)
        }
        SettingSlider {
            enabled: overview.view.enable
            icon: "splitscreen_right"
            title: Translation.tr("Columns")
            from: 1
            to: 20
            stepSize: 1
            format: v => `${Math.round(v)}`
            value: overview.view.columns
            onPicked: v => overview.view.columns = Math.round(v)
        }
        SettingSlider {
            enabled: overview.view.enable
            icon: "loupe"
            title: Translation.tr("Size of each workspace")
            subtitle: Translation.tr("Compared with the screen")
            from: 0.01
            to: 1
            stepSize: 0.01
            value: overview.view.scale
            onPicked: v => overview.view.scale = Math.round(v * 100) / 100
        }
        SettingChoice {
            enabled: overview.view.enable
            icon: "swap_horiz"
            title: Translation.tr("Order of the columns")
            value: overview.view.orderRightLeft
            options: [
                { value: false, name: Translation.tr("Left to right") },
                { value: true, name: Translation.tr("Right to left") }
            ]
            onPicked: value => overview.view.orderRightLeft = value
        }
        SettingChoice {
            enabled: overview.view.enable
            icon: "swap_vert"
            title: Translation.tr("Order of the rows")
            value: overview.view.orderBottomUp
            options: [
                { value: false, name: Translation.tr("Top-down") },
                { value: true, name: Translation.tr("Bottom-up") }
            ]
            onPicked: value => overview.view.orderBottomUp = value
        }
        SettingSwitch {
            enabled: overview.view.enable
            icon: "center_focus_strong"
            title: Translation.tr("Icon in the center of each window")
            subtitle: Translation.tr("Off, it is in a corner")
            checked: overview.view.centerIcons
            onChanged: on => overview.view.centerIcons = on
        }
    }

    SettingGroup {
        section: "lock"
        title: Translation.tr("Lock screen")
        SettingSwitch {
            icon: "account_circle"
            title: Translation.tr("Lock when starting the session")
            checked: Config.options.lock.launchOnStartup
            onChanged: on => Config.options.lock.launchOnStartup = on
        }
        SettingSwitch {
            icon: "settings_power"
            title: Translation.tr("Ask for the password to turn off or restart")
            subtitle: Translation.tr("From the lock screen. Holding the button of the computer still turns it off.")
            checked: Config.options.lock.security.requirePasswordToPower
            onChanged: on => Config.options.lock.security.requirePasswordToPower = on
        }
        SettingSwitch {
            icon: "key_vertical"
            title: Translation.tr("Open the keyring when unlocking")
            subtitle: Translation.tr("It is where the browser and other programs keep their passwords")
            checked: Config.options.lock.security.unlockKeyring
            onChanged: on => Config.options.lock.security.unlockKeyring = on
        }
        SettingSwitch {
            icon: "center_focus_weak"
            title: Translation.tr("Clock in the center")
            subtitle: Translation.tr("Off, it stays where it is on the desktop")
            checked: Config.options.lock.centerClock
            onChanged: on => Config.options.lock.centerClock = on
        }
        SettingSwitch {
            icon: "info"
            title: Translation.tr("Say that it is locked")
            checked: Config.options.lock.showLockedText
            onChanged: on => Config.options.lock.showLockedText = on
        }
        SettingSwitch {
            icon: "shapes"
            title: Translation.tr("Shapes instead of dots in the password")
            checked: Config.options.lock.materialShapeChars
            onChanged: on => Config.options.lock.materialShapeChars = on
        }
        SettingSwitch {
            icon: "blur_on"
            title: Translation.tr("Blur the wallpaper")
            checked: Config.options.lock.blur.enable
            onChanged: on => Config.options.lock.blur.enable = on
        }
        SettingSlider {
            enabled: Config.options.lock.blur.enable
            icon: "loupe"
            title: Translation.tr("Zoom of the blurred wallpaper")
            from: 0.01
            to: 1.5
            stepSize: 0.01
            value: Config.options.lock.blur.extraZoom
            onPicked: v => Config.options.lock.blur.extraZoom = Math.round(v * 100) / 100
        }
    }

    SettingGroup {
        id: region
        readonly property var targets: Config.options.regionSelector.targetRegions
        section: "screenshots"
        title: Translation.tr("Screenshots")
        SettingSwitch {
            icon: "select_window"
            title: Translation.tr("Suggest the windows")
            subtitle: Translation.tr("One click takes the whole window")
            checked: region.targets.windows
            onChanged: on => region.targets.windows = on
        }
        SettingSwitch {
            icon: "right_panel_open"
            title: Translation.tr("Suggest the panels")
            checked: region.targets.layers
            onChanged: on => region.targets.layers = on
        }
        SettingSwitch {
            icon: "image_search"
            title: Translation.tr("Suggest the images that are on the screen")
            subtitle: Translation.tr("They are looked for in this computer, without artificial intelligence. It is not always right.")
            checked: region.targets.content
            onChanged: on => region.targets.content = on
        }
        SettingSwitch {
            icon: "point_scan"
            title: Translation.tr("Show aim lines")
            checked: Config.options.regionSelector.rect.showAimLines
            onChanged: on => Config.options.regionSelector.rect.showAimLines = on
        }
        SettingChoice {
            icon: "gesture"
            title: Translation.tr("Search with Google Lens")
            subtitle: Translation.tr("How what is searched for is marked")
            value: Config.options.search.imageSearch.useCircleSelection
            options: [
                { value: false, name: Translation.tr("With a rectangle") },
                { value: true, name: Translation.tr("Circling it") }
            ]
            onPicked: value => Config.options.search.imageSearch.useCircleSelection = value
        }
    }

    SettingGroup {
        section: "osd"
        title: Translation.tr("On-screen display")
        SettingSlider {
            icon: "timer"
            title: Translation.tr("How long the volume and the brightness are shown")
            from: 100
            to: 3000
            stepSize: 100
            format: v => `${(v / 1000).toLocaleString(Qt.locale(), "f", 1)} s`
            value: Config.options.osd.timeout
            onPicked: v => Config.options.osd.timeout = Math.round(v)
        }
    }

    SettingGroup {
        section: "game"
        title: Translation.tr("Game panel")
        description: Translation.tr("It opens with Super + G on top of any game")
        SettingSwitch {
            icon: "high_density"
            title: Translation.tr("Enable opening zoom animation")
            checked: Config.options.overlay.openingZoomAnimation
            onChanged: on => Config.options.overlay.openingZoomAnimation = on
        }
        SettingSwitch {
            icon: "tonality"
            title: Translation.tr("Darken screen")
            checked: Config.options.overlay.darkenScreen
            onChanged: on => Config.options.overlay.darkenScreen = on
        }
        SettingText {
            id: crosshair
            icon: "point_scan"
            title: Translation.tr("Code of the crosshair")
            subtitle: Translation.tr("The one of Valorant. It is made on the web page and pasted here.")
            wide: true
            value: Config.options.crosshair.code
            onEdited: text => Config.options.crosshair.code = text
            SettingButton {
                symbol: "open_in_new"
                buttonText: Translation.tr("Open editor")
                tip: "www.vcrdb.net"
                onClicked: Qt.openUrlExternally(`https://www.vcrdb.net/builder?c=${encodeURIComponent(crosshair.value)}`)
            }
        }
        SettingText {
            icon: "image"
            title: Translation.tr("Floating image")
            subtitle: Translation.tr("The address of an image on the internet or in this computer")
            wide: true
            value: Config.options.overlay.floatingImage.imageSource
            onEdited: text => Config.options.overlay.floatingImage.imageSource = text
        }
    }
}
