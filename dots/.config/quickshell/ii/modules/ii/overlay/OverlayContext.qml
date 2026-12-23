pragma Singleton
pragma ComponentBehavior: Bound
import Quickshell
import qs.services

Singleton {
    id: root
    
    signal requestCenter(string identifier)

    readonly property list<var> availableWidgets: [
        { identifier: "crosshair", name: Translation.tr("Crosshair"), materialSymbol: "point_scan" },
        { identifier: "fpsLimiter", name: Translation.tr("FPS limit"), materialSymbol: "animation" },
        { identifier: "floatingImage", name: Translation.tr("Floating image"), materialSymbol: "imagesmode" },
        { identifier: "recorder", name: Translation.tr("Screen recording"), materialSymbol: "screen_record" },
        { identifier: "resources", name: Translation.tr("Resources"), materialSymbol: "browse_activity" },
        { identifier: "notes", name: Translation.tr("Notes"), materialSymbol: "note_stack" },
        { identifier: "volumeMixer", name: Translation.tr("Volume mixer"), materialSymbol: "volume_up" },
    ]
    
    readonly property bool hasPinnedWidgets: root.pinnedWidgetIdentifiers.length > 0

    property list<string> pinnedWidgetIdentifiers: []
    property list<var> clickableWidgets: []

    function pin(identifier: string, pin = true) {
        if (pin) {
            if (!root.pinnedWidgetIdentifiers.includes(identifier)) {
                root.pinnedWidgetIdentifiers.push(identifier)
            }
        } else {
            root.pinnedWidgetIdentifiers = root.pinnedWidgetIdentifiers.filter(id => id !== identifier)
        }
    }

    function registerClickableWidget(widget: var, clickable = true) {
        if (clickable) {
            if (!root.clickableWidgets.includes(widget)) {
                root.clickableWidgets.push(widget)
            }
        } else {
            root.clickableWidgets = root.clickableWidgets.filter(w => w !== widget)
        }
    }
}
