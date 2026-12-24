import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

/** `moved` while dragging and `picked` when it is let go. */
SettingRow {
    id: root
    Accessible.ignored: true // Its control says it all
    property real value: 0
    property real from: 0
    property real to: 1
    property real stepSize: 0
    property var format: v => `${Math.round(v * 100)} %`
    property real sliderWidth: 230

    signal moved(real value)
    signal picked(real value)

    StyledSlider {
        id: slider
        opacity: root.enabled ? 1 : 0.5
        Layout.preferredWidth: root.sliderWidth
        Layout.fillWidth: false
        configuration: StyledSlider.Configuration.XS
        from: root.from
        to: root.to
        stepSize: root.stepSize
        snapMode: root.stepSize > 0 ? Slider.SnapAlways : Slider.NoSnap
        value: root.value
        tooltipContent: root.format(slider.value)
        stopIndicatorValues: []
        activeFocusOnTab: true
        Accessible.name: root.title
        Accessible.description: root.subtitle
        onMoved: {
            root.moved(slider.value);
            if (!slider.pressed) settled.restart();
        }
        onPressedChanged: if (!slider.pressed) settled.restart()
        // Also joins the steps given with the keyboard.
        Timer {
            id: settled
            interval: 150
            onTriggered: {
                if (Math.abs(slider.value - root.value) > 1e-4) root.picked(slider.value);
                release.restart();
            }
        }
        Timer {
            id: release
            interval: 900
            onTriggered: slider.value = Qt.binding(() => root.value)
        }
    }
    StyledText {
        Layout.preferredWidth: 56
        opacity: root.enabled ? 1 : 0.5
        horizontalAlignment: Text.AlignRight
        text: root.format(slider.value)
        font.features: ({ "tnum": 1 })
        color: Appearance.colors.colOnSurfaceVariant
    }
}
