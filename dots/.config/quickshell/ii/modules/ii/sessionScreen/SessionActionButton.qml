import qs.modules.common
import qs.modules.common.widgets
import QtQuick
import QtQuick.Layouts

RippleButton {
    id: button

    property string buttonIcon
    property string buttonText
    property real size: 120

    showFocus: false
    buttonRadius: (button.focus || button.down) ? size / 2 : Appearance.rounding.verylarge
    colBackground: button.focus ? Appearance.colors.colPrimary : 
        Appearance.colors.colSecondaryContainer
    colBackgroundHover: button.focus ? Appearance.colors.colPrimary : Appearance.colors.colSecondaryContainerHover
    colRipple: Appearance.colors.colPrimaryActive
    property color colText: (button.down || button.focus) ?
        Appearance.m3colors.m3onPrimary : Appearance.colors.colOnLayer0

    Layout.alignment: Qt.AlignHCenter | Qt.AlignVCenter
    background.implicitHeight: size
    background.implicitWidth: size

    Behavior on buttonRadius {
        animation: Appearance.animation.elementMoveFast.numberAnimation.createObject(this)
    }

    contentItem: MaterialSymbol {
        id: icon
        anchors.fill: parent
        color: button.colText
        horizontalAlignment: Text.AlignHCenter
        iconSize: 45
        text: buttonIcon
    }

    // Only one is lit: the mouse takes the focus when it moves, not by being there when this opens.
    HoverHandler {
        property var last: null
        onHoveredChanged: if (!hovered) last = null
        onPointChanged: {
            if (!hovered) return;
            const at = point.scenePosition;
            if (last && (last.x !== at.x || last.y !== at.y) && !button.focus) button.forceActiveFocus(Qt.MouseFocusReason);
            last = at;
        }
    }

}
