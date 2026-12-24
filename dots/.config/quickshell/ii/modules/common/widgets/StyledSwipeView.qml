import QtQuick
import QtQuick.Controls

/**
 * Pages that slide to the side. Mirrored, Qt goes to another page by itself when the width changes, which also happens on opening: it
 * believes that the finger moved it. So it only looks at what page is in view while it is really being dragged.
 */
SwipeView {
    id: root

    Binding {
        target: root.contentItem
        property: "highlightRangeMode"
        value: ListView.ApplyRange
        when: root.mirrored && !root.contentItem.dragging && !root.contentItem.flicking
    }
}
