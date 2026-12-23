pragma ComponentBehavior: Bound
pragma Singleton
import QtQuick
import Quickshell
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

    function getCommand(x, y, width, height, screenshotPath, action, saveDir = "") {
        const region = [x, y, width, height].map(Math.round);
        const crop = (what, ...options) => ["liminal", "shot", "crop", ...options, "--", screenshotPath, region.join(","), what];
        const recorded = `${region[0]},${region[1]} ${region[2]}x${region[3]}`;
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
