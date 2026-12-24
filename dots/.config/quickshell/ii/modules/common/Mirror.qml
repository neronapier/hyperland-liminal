pragma Singleton
import QtQuick
import Quickshell
import qs.services

/**
 * What Qt does not turn over by itself where the language is written from right to left: drawings that are placed by hand from the
 * left, and icons that point somewhere. Who asks is mirrored or not on its own (`LayoutMirroring`), so nothing changes in the rest.
 */
Singleton {
    id: root

    /** As in Android: neither clocks, nor the controls of a song, nor what turns something on the screen (`rotate_left`). */
    readonly property var symbols: new Set(["arrow_back", "arrow_forward", "arrow_right_alt", "article", "assignment", "backspace", "chat",
        "chevron_left", "chevron_right", "door_open", "drive_file_move", "fact_check", "format_align_left", "input", "keyboard_return",
        "keyboard_tab", "list", "login", "logout", "menu_book", "message", "note_add", "notes", "open_in_new", "queue_music",
        "receipt_long", "redo", "reply", "right_panel_open", "screen_share", "side_navigation", "sort", "subdirectory_arrow_left",
        "trending_up", "undo", "view_list", "volume_off", "volume_up"])
    /** The same with the names of Fluent, for the other family. */
    readonly property var icons: new Set(["arrow-enter-left", "arrow-left", "arrow-right", "chevron-left", "chevron-right", "open",
        "speaker", "speaker-0", "speaker-1", "speaker-2-filled", "speaker-mute", "speaker-none", "speaker-off"])

    /** The arrows that go back and forward, for the shortcuts: `Alt+${Mirror.back}`. */
    readonly property string back: Translation.rightToLeft ? "Right" : "Left"
    readonly property string forward: Translation.rightToLeft ? "Left" : "Right"
    /** The same, as they are shown. */
    readonly property string backKey: Translation.rightToLeft ? "→" : "←"
    readonly property string forwardKey: Translation.rightToLeft ? "←" : "→"

    readonly property Component flip: Component {
        Scale {
            required property Item of
            origin.x: of.width / 2
            xScale: -1
        }
    }

    /** `transform: Mirror.turn(root)`, for what has no text inside. */
    function turn(item: Item): list<QtObject> {
        return item.LayoutMirroring.enabled ? [root.flip.createObject(item, { of: item })] : [];
    }
}
