import QtQuick
import qs.services

/**
 * Put once in a panel, it mirrors everything the panel has when the language is written from right to left. Qt does the rest: rows, lists,
 * anchors with their margins, the side of the texts. What is placed by hand with `x` is for `Mirror`, and the sides of the screen
 * that a panel is attached to, for `Translation.rightToLeft`. The windows of the programs say it themselves, in their root.
 */
Item {
    id: root

    Binding {
        target: root.parent?.LayoutMirroring ?? null
        property: "enabled"
        value: Translation.rightToLeft
    }
    Binding {
        target: root.parent?.LayoutMirroring ?? null
        property: "childrenInherit"
        value: true
    }
}
