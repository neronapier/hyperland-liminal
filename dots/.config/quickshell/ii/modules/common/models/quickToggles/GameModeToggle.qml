import QtQuick
import Quickshell.Io
import qs.modules.common
import qs.modules.common.models.hyprland
import qs.services

QuickToggleModel {
    id: root
    name: Translation.tr("Game mode")
    // Reducing motion also turns the animations off, but nothing else
    toggled: !confOpt.value && !(Config.options.appearance.reduceMotion && blurOpt.value)
    icon: "gamepad"

    mainAction: () => {
        root.toggled = !root.toggled;
        if (root.toggled) {
            HyprlandConfig.setMany({
                "animations:enabled": 0,
                "decoration:shadow:enabled": 0,
                "decoration:blur:enabled": 0,
                "general:gaps_in": 0,
                "general:gaps_out": 0,
                "general:border_size": 1,
                "decoration:rounding": 0,
                "general:allow_tearing": 1
            });
        } else {
            HyprlandConfig.resetMany([ //
                "animations:enabled", //
                "decoration:shadow:enabled", //
                "decoration:blur:enabled", //
                "general:gaps_in", //
                "general:gaps_out", //
                "general:border_size", //
                "decoration:rounding", //
                "general:allow_tearing", //
            ]);
            if (Config.options.appearance.reduceMotion) HyprlandConfig.set("animations:enabled", "false");
        }
    }

    HyprlandConfigOption {
        id: confOpt
        key: "animations:enabled"
    }
    HyprlandConfigOption {
        id: blurOpt
        key: "decoration:blur:enabled"
    }

    tooltipText: Translation.tr("Game mode")
}
