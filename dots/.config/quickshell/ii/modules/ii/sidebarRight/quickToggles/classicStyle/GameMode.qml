import qs.modules.common.models.quickToggles
import qs.modules.common.widgets

QuickToggleButton {
    buttonIcon: "gamepad"
    toggled: game.toggled
    onClicked: game.mainAction()

    GameModeToggle {
        id: game
    }
    StyledToolTip {
        text: game.tooltipText
    }
}
