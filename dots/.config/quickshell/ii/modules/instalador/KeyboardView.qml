pragma ComponentBehavior: Bound
import QtQuick
import qs.modules.common
import qs.modules.common.widgets

/** Drawing of the keyboard, with what each key types: `keys` as given by `liminal-setup keys`. */
Item {
    id: root
    LayoutMirroring.enabled: false // Its keys are where they are on the desk
    LayoutMirroring.childrenInherit: true
    property var keys: ({})
    property bool iso: true // 105 keys, with one more next to the left Shift

    readonly property real gap: 4
    readonly property real unit: (width + gap) / 15
    implicitHeight: 4 * unit

    component Glyph: StyledText {
        shouldUseNumberFont: false
        font.pixelSize: 14
        color: Appearance.colors.colOnSurface
    }

    readonly property var rows: {
        const run = (p, n) => Array.from({ length: n }, (_, i) => ({ k: `${p}${String(i + 1).padStart(2, "0")}`, w: 1 }));
        return [
            [{ k: "TLDE", w: 1 }, ...run("AE", 12), { icon: "backspace", w: 2 }],
            [{ icon: "keyboard_tab", w: 1.5 }, ...run("AD", 12), root.iso ? { icon: "keyboard_return", w: 1.5 } : { k: "BKSL", w: 1.5 }],
            [{ icon: "keyboard_capslock", w: 1.75 }, ...run("AC", 11), ...(root.iso ? [{ k: "BKSL", w: 1 }, { w: 1.25 }] : [{ icon: "keyboard_return", w: 2.25 }])],
            [{ icon: "shift", w: root.iso ? 1.25 : 2.25 }, ...(root.iso ? [{ k: "LSGT", w: 1 }] : []), ...run("AB", 10), { icon: "shift", w: 2.75 }]
        ];
    }

    Column {
        spacing: root.gap
        Repeater {
            model: root.rows
            delegate: Row {
                id: row
                required property var modelData
                spacing: root.gap
                Repeater {
                    model: row.modelData
                    delegate: Rectangle {
                        id: key
                        required property var modelData
                        readonly property var types: root.keys[modelData.k ?? ""] ?? ["", "", "", ""]
                        // A letter and its capital say the same: one is enough, as on real keys
                        readonly property bool letter: types[0] !== types[1] && types[0].toUpperCase() === types[1]
                        width: modelData.w * root.unit - root.gap
                        height: root.unit - root.gap
                        radius: 7
                        color: modelData.k ? Appearance.colors.colLayer3 : Appearance.colors.colLayer1
                        border.width: 1
                        border.color: Appearance.colors.colOutlineVariant

                        MaterialSymbol {
                            anchors.centerIn: parent
                            text: key.modelData.icon ?? ""
                            iconSize: 18
                            color: Appearance.colors.colOnSurfaceVariant
                        }
                        Glyph {
                            anchors { left: parent.left; top: parent.top; leftMargin: 8; topMargin: 3 }
                            text: key.types[1]
                        }
                        Glyph {
                            anchors { left: parent.left; bottom: parent.bottom; leftMargin: 8; bottomMargin: 3 }
                            text: key.letter ? "" : key.types[0]
                        }
                        Glyph {
                            anchors { right: parent.right; bottom: parent.bottom; rightMargin: 8; bottomMargin: 3 }
                            text: key.types[2] !== key.types[0] ? key.types[2] : ""
                            color: Appearance.colors.colPrimary
                        }
                    }
                }
            }
        }
    }
}
