import QtQuick
import QtQuick.Controls
import qs.services
import qs.modules.common
import qs.modules.common.functions

/**
 * Small slider for the size of the icons.
 */
Slider {
    id: root
    implicitHeight: 24
    focusPolicy: Qt.TabFocus
    Accessible.name: Translation.tr("Size of the icons")
    background: Rectangle {
        id: track
        transform: root.mirrored ? Mirror.turn(track) : []
        x: root.leftPadding
        y: (root.height - height) / 2
        width: root.availableWidth
        height: 4
        radius: 2
        color: ColorUtils.applyAlpha(Appearance.colors.colOnLayer1, 0.2)
        Rectangle {
            width: root.position * parent.width
            height: parent.height
            radius: 2
            color: Appearance.colors.colPrimary
        }
    }
    handle: Rectangle {
        x: root.leftPadding + root.visualPosition * (root.availableWidth - width)
        y: (root.height - height) / 2
        width: 14
        height: 14
        radius: 7
        color: Appearance.colors.colPrimary
        border.width: root.visualFocus ? 3 : 0
        border.color: Appearance.colors.colOnLayer1
    }
}
