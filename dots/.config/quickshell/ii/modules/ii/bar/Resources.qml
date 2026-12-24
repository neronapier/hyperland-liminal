import qs
import qs.modules.common
import qs.services
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Hyprland

MouseArea {
    id: root
    property bool borderless: Config.options.bar.borderless
    property bool alwaysShowAllResources: false
    implicitWidth: rowLayout.implicitWidth + rowLayout.anchors.leftMargin + rowLayout.anchors.rightMargin
    implicitHeight: Appearance.sizes.barHeight
    hoverEnabled: !Config.options.bar.tooltips.clickToShow

    readonly property var bar: root.QsWindow.window
    readonly property HyprlandMonitor monitor: root.bar ? Hyprland.monitorFor(root.bar.screen) : null
    readonly property bool covered: GlobalStates.screenLocked
        || (Config.options.bar.autoHide.enable && !(root.bar?.mustShow ?? true))
        || (root.monitor?.activeWorkspace?.toplevels.values.some(w => w.wayland?.fullscreen) ?? false)
    readonly property GpuReading reading: GpuReading { active: root.visible && !root.covered }

    RowLayout {
        id: rowLayout

        spacing: 0
        anchors.fill: parent
        anchors.leftMargin: 4
        anchors.rightMargin: 4

        Resource {
            iconName: "memory"
            percentage: ResourceUsage.memoryUsedPercentage
            warningThreshold: Config.options.bar.resources.memoryWarningThreshold
        }

        Resource {
            iconName: "swap_horiz"
            percentage: ResourceUsage.swapUsedPercentage
            shown: (Config.options.bar.resources.alwaysShowSwap && percentage > 0) || 
                (MprisController.activePlayer?.trackTitle == null) ||
                root.alwaysShowAllResources
            Layout.leftMargin: shown ? 6 : 0
            warningThreshold: Config.options.bar.resources.swapWarningThreshold
        }

        Resource {
            iconName: "planner_review"
            percentage: ResourceUsage.cpuUsage
            shown: Config.options.bar.resources.alwaysShowCpu || 
                !(MprisController.activePlayer?.trackTitle?.length > 0) ||
                root.alwaysShowAllResources
            Layout.leftMargin: shown ? 6 : 0
            warningThreshold: Config.options.bar.resources.cpuWarningThreshold
        }

        Resource {
            iconName: "developer_board"
            percentage: GpuUsage.memoryUsedPercentage
            shown: GpuUsage.available
            Layout.leftMargin: shown ? 6 : 0
            warningThreshold: 90
        }

    }

    ResourcesPopup {
        hoverTarget: root
    }
}
