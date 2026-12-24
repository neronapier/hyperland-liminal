//@ pragma UseQApplication
//@ pragma Env QS_NO_RELOAD_POPUP=1
//@ pragma Env QT_QUICK_CONTROLS_STYLE=Basic
//@ pragma Env QT_QUICK_FLICKABLE_WHEEL_DECELERATION=10000

// Remove two slashes below and adjust the value to change the UI scale
////@ pragma Env QT_SCALE_FACTOR=1

import QtQuick.Controls // Before any other, or Qt may start with the Material style
import "modules/common"
import "services"
import "panelFamilies" // Quickshell only finds the modules of the files that are imported from here

import QtQuick
import QtQuick.Window
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland

ShellRoot {
    id: root

    // Stuff for every panel family
    ReloadPopup {}

    Component.onCompleted: {
        Directories.clean()
        MaterialThemeLoader.reapplyTheme()
        Hyprsunset.load()
        Idle.load()
        FirstRunExperience.load()
        ConflictKiller.load()
        Cliphist.refresh()
        Wallpapers.load()
        Updates.load()
        AutoRotation.load()
        NvidiaCard.load()
    }

    // One that was running goes on, and warns, although the panel that shows it has not been opened yet
    readonly property bool pomodoro: Persistent.ready && Persistent.states.timer.pomodoro.running && TimerService.pomodoroRunning

    // Panel families. A Loader reads its file when it is created: with the components written here, both would be read at the start.
    property list<string> families: ["ii", "waffle"]
    function cyclePanelFamily() {
        // Each family has its own lock screen: without it, the session could only be opened again from a console.
        if (GlobalStates.screenLocked) return;
        const currentIndex = families.indexOf(Config.options.panelFamily)
        const nextIndex = (currentIndex + 1) % families.length
        Config.options.panelFamily = families[nextIndex]
    }

    component PanelFamilyLoader: LazyLoader {
        required property string identifier
        property bool extraCondition: true
        active: Config.ready && Translation.ready && Config.options.panelFamily === identifier && extraCondition
    }
    
    PanelFamilyLoader {
        identifier: "ii"
        component: Loader { source: "panelFamilies/IllogicalImpulseFamily.qml" }
    }

    PanelFamilyLoader {
        identifier: "waffle"
        component: Loader { source: "panelFamilies/WaffleFamily.qml" }
    }


    // Shortcuts
    IpcHandler {
        target: "panelFamily"

        function cycle(): void {
            root.cyclePanelFamily()
        }
    }

    GlobalShortcut {
        name: "panelFamilyCycle"
        description: "Cycles panel family"

        onPressed: root.cyclePanelFamily()
    }
}

