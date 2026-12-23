import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

/** A button of a row or a dialog: quiet by default, `primary` for the main action. */
RippleButton {
    id: root
    property string symbol
    property bool primary: false
    property bool danger: false
    property bool busy: false
    property string tip
    readonly property bool iconOnly: root.symbol.length > 0 && root.buttonText.length === 0
    property color colText: root.primary ? Appearance.colors.colOnPrimary
        : root.danger ? Appearance.colors.colError
        : root.iconOnly ? Appearance.colors.colOnSurfaceVariant : Appearance.colors.colOnSecondaryContainer

    activeFocusOnTab: true
    implicitHeight: 36
    implicitWidth: root.iconOnly ? 36 : content.implicitWidth + 32
    buttonRadius: Appearance.rounding.full
    colBackground: root.primary ? Appearance.colors.colPrimary : root.iconOnly || root.danger ? "transparent" : Appearance.colors.colSecondaryContainer
    colBackgroundHover: root.primary ? Appearance.colors.colPrimaryHover : root.iconOnly || root.danger ? Appearance.colors.colLayer3Hover : Appearance.colors.colSecondaryContainerHover
    colRipple: root.primary ? Appearance.colors.colPrimaryActive : root.iconOnly || root.danger ? Appearance.colors.colLayer3Active : Appearance.colors.colSecondaryContainerActive
    scale: root.down ? 0.97 : 1
    Behavior on scale {
        NumberAnimation { duration: 120; easing.type: Easing.OutCubic }
    }

    Accessible.name: root.buttonText.length > 0 ? root.buttonText : root.tip
    Keys.onReturnPressed: root.click()
    Keys.onEnterPressed: root.click()

    contentItem: Item {
        implicitWidth: content.implicitWidth
        RowLayout {
            id: content
            anchors.centerIn: parent
            spacing: 6
            MaterialSymbol {
                visible: root.symbol.length > 0
                text: root.symbol
                iconSize: Appearance.font.pixelSize.larger
                color: root.colText
            }
            StyledText {
                visible: root.buttonText.length > 0
                text: root.buttonText
                color: root.colText
                font.weight: Font.Medium
            }
        }
    }

    FocusRing { radius: height / 2 }
    StyledToolTip {
        extraVisibleCondition: root.tip.length > 0
        text: root.tip
    }
}
