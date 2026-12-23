import qs.modules.common.widgets

/** Inside its control: outside, the edge of the pane would cut it. */
FocusOutline {
    gap: 0
    radius: target?.background?.radius ?? Looks.radius.medium
    border.color: Looks.colors.fg
}
