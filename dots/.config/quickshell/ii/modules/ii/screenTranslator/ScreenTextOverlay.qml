pragma ComponentBehavior: Bound

import QtQuick
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** Each translation over its paragraph, with the colors and the size of the original. */
Item {
    id: root

    required property var paragraphs
    required property var translations
    /** Of a point of the screenshot to one of this window, which are not the same with a scaled monitor. */
    required property real ratio
    /** That of what is written, and not that of the interface. */
    readonly property bool rightToLeft: Qt.locale(Translation.translatorTarget).textDirection === Qt.RightToLeft

    Repeater {
        model: root.paragraphs.length
        delegate: Rectangle {
            id: box
            required property int index
            readonly property var paragraph: root.paragraphs[box.index]
            readonly property string text: root.translations[box.index] ?? ""
            readonly property real margin: 3
            readonly property real natural: box.paragraph.w * root.ratio + margin * 2
            readonly property real size: Math.max(8, Math.round(box.paragraph.size * root.ratio))
            /** What was read ends where its letters do, and a line needs the space of all of them. */
            readonly property real over: Math.max(margin, box.size * 0.3)

            /** A name stays as it was, and what is under is seen. */
            readonly property bool same: box.text === box.paragraph.text

            visible: box.text !== ""
            Accessible.role: Accessible.StaticText
            Accessible.name: box.text
            x: box.paragraph.x * root.ratio - margin
            y: box.paragraph.y * root.ratio - over
            // It may be longer in the other language: it goes on over what is empty to its right
            width: box.paragraph.lines > 1 ? natural : Math.max(natural, Math.min(natural + Math.max(0, box.paragraph.room - 4) * root.ratio, full.advanceWidth + margin * 2 + 2))
            height: box.paragraph.h * root.ratio + over * 2
            radius: Appearance.rounding.unsharpen
            color: box.same ? "transparent" : box.paragraph.background

            TextMetrics {
                id: full
                text: box.text
                font: written.font
            }
            StyledText {
                id: written
                visible: !box.same
                Accessible.ignored: true
                anchors.fill: parent
                anchors.leftMargin: box.margin
                anchors.rightMargin: box.margin
                text: (root.rightToLeft ? "\u200f" : "\u200e") + box.text // Or a first word in another alphabet would turn the sentence
                horizontalAlignment: root.rightToLeft ? Text.AlignRight : Text.AlignLeft
                color: box.paragraph.ink
                renderType: Text.QtRendering // It is enlarged with the wheel
                wrapMode: box.paragraph.lines > 1 ? Text.Wrap : Text.NoWrap
                fontSizeMode: Text.Fit
                minimumPixelSize: 6
                font.pixelSize: box.size
            }
        }
    }
}
