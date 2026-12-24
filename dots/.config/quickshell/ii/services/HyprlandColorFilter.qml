pragma Singleton

import QtQuick
import Quickshell

import qs.modules.common.models.hyprland

/**
 * Changes the colors of the whole screen for whoever confuses some of them. Hyprland does it when it finishes each
 * picture; with none chosen the option is not even set, so it costs nothing.
 */
Singleton {
    id: root

    readonly property var filters: ["protanopia", "deuteranopia", "tritanopia", "grayscale"]
    /** One of `filters`, or empty. The anti-flashbang uses the same option, so there is only one of them at a time. */
    readonly property string current: root.filters.find(f => option.value === root.path(f)) ?? ""

    function path(filter: string): string {
        return Quickshell.shellPath(`services/hyprlandColorFilter/${filter}.glsl`);
    }
    function choose(filter: string) {
        if (root.filters.includes(filter)) HyprlandConfig.set("decoration:screen_shader", root.path(filter));
        // The other one would be left without this other option, which is only for it
        else HyprlandConfig.resetMany(["decoration:screen_shader", "debug:damage_tracking"]);
    }

    HyprlandConfigOption {
        id: option
        key: "decoration:screen_shader"
    }
}
