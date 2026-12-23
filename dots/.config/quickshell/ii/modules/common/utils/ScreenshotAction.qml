pragma ComponentBehavior: Bound
pragma Singleton
import QtQuick
import Quickshell
import Quickshell.Hyprland
import qs.modules.common

Singleton {
    id: root

    enum Action {
        Copy,
        Edit,
        Search,
        CharRecognition,
        Record,
        RecordWithSound
    }

    property string imageSearchEngineBaseUrl: Config.options.search.imageSearch.imageSearchEngineBaseUrl

    // The region is in the units of the screen, counted from its corner
    function getCommand(x, y, width, height, screen, screenshotPath, action, saveDir = "") {
        const scale = Hyprland.monitorFor(screen)?.scale ?? 1;
        const region = [x, y, width, height].map(n => Math.round(n * scale)); // Of the picture
        const crop = (what, ...options) => ["liminal", "shot", "crop", ...options, "--", screenshotPath, region.join(","), what];
        // The recorder counts from the corner of the whole desktop, and without the scale
        const recorded = `${Math.round(screen.x + x)},${Math.round(screen.y + y)} ${Math.round(width)}x${Math.round(height)}`;
        switch (action) {
            case ScreenshotAction.Action.Copy:
                return saveDir === "" ? crop("copy") : crop("copy", "--save", saveDir);
            case ScreenshotAction.Action.Edit:
                return Config.options.regionSelector.annotation.useSatty ? crop("edit", "--satty") : crop("edit");
            case ScreenshotAction.Action.Search:
                return crop("search", "--engine", root.imageSearchEngineBaseUrl);
            case ScreenshotAction.Action.CharRecognition:
                return crop("text");
            case ScreenshotAction.Action.Record:
                return ["liminal", "record", "--region", recorded];
            case ScreenshotAction.Action.RecordWithSound:
                return ["liminal", "record", "--region", recorded, "--sound"];
            default:
                console.warn("[Region Selector] Unknown snip action, skipping snip.");
                return;
        }
    }
}
