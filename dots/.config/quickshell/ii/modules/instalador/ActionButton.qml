import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

RippleButton {
    id: root

    property string symbol: ""
    property bool iconAtEnd: false
    property bool primary: false
    property bool danger: false
    readonly property color colContent: !enabled ? Appearance.colors.colOnSurfaceVariant : danger ? Appearance.colors.colOnErrorContainer : primary ? Appearance.colors.colOnPrimary : Appearance.colors.colOnSecondaryContainer

    /** Hovered and pressed, away from the colour of the text: it can always be read at least as well as at rest. */
    function away(base, amount) {
        return root.colContent.hslLightness < base.hslLightness ? Qt.lighter(base, amount) : Qt.darker(base, amount);
    }

    implicitHeight: 38
    opacity: enabled ? 1 : 0.8
    implicitWidth: Math.max(96, row.implicitWidth + 36)
    buttonRadius: Appearance.rounding.full
    toggled: primary && !danger
    colBackground: danger ? Appearance.colors.colErrorContainer : Appearance.colors.colSecondaryContainer
    colBackgroundHover: away(colBackground, 1.12)
    colRipple: away(colBackground, 1.25)
    colBackgroundToggledHover: away(colBackgroundToggled, 1.12)
    colRippleToggled: away(colBackgroundToggled, 1.25)
    activeFocusOnTab: true
    focusPolicy: Qt.StrongFocus
    Accessible.name: buttonText

    scale: down ? 0.97 : 1
    Behavior on scale {
        NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
    }

    Keys.onReturnPressed: event => { if (!event.isAutoRepeat) root.click() }
    Keys.onEnterPressed: event => { if (!event.isAutoRepeat) root.click() }

    FocusRing { target: root; radius: height / 2 }

    contentItem: Item {
        RowLayout {
            id: row
            anchors.centerIn: parent
            spacing: 6
            layoutDirection: root.iconAtEnd ? Qt.RightToLeft : Qt.LeftToRight
            MaterialSymbol {
                visible: root.symbol !== ""
                text: root.symbol
                iconSize: Appearance.font.pixelSize.larger
                color: root.colContent
            }
            StyledText {
                text: root.buttonText
                color: root.colContent
            }
        }
    }
}
