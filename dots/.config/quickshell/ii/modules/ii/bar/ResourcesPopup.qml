import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.services
import QtQuick
import QtQuick.Layouts

StyledPopup {
    id: root

    readonly property GpuReading reading: GpuReading { active: root.active }

    // Helper function to format KB to GB
    function formatKB(kb) {
        return StringUtils.decimal(kb / (1024 * 1024)) + " GB";
    }

    Row {
        anchors.centerIn: parent
        spacing: 12

        ColumnLayout {
            anchors.top: parent.top
            spacing: 8

            StyledPopupHeaderRow {
                icon: "memory"
                label: "RAM"
            }
            ColumnLayout {
                spacing: 4
                StyledPopupValueRow {
                    icon: "clock_loader_60"
                    label: Translation.tr("Used:")
                    value: root.formatKB(ResourceUsage.memoryUsed)
                }
                StyledPopupValueRow {
                    icon: "check_circle"
                    label: Translation.tr("Free:")
                    value: root.formatKB(ResourceUsage.memoryFree)
                }
                StyledPopupValueRow {
                    icon: "empty_dashboard"
                    label: Translation.tr("Total:")
                    value: root.formatKB(ResourceUsage.memoryTotal)
                }
            }
        }

        ColumnLayout {
            visible: ResourceUsage.swapTotal > 0
            anchors.top: parent.top
            spacing: 8

            StyledPopupHeaderRow {
                icon: "swap_horiz"
                label: Translation.tr("Swap")
            }
            ColumnLayout {
                spacing: 4
                StyledPopupValueRow {
                    icon: "clock_loader_60"
                    label: Translation.tr("Used:")
                    value: root.formatKB(ResourceUsage.swapUsed)
                }
                StyledPopupValueRow {
                    icon: "check_circle"
                    label: Translation.tr("Free:")
                    value: root.formatKB(ResourceUsage.swapFree)
                }
                StyledPopupValueRow {
                    icon: "empty_dashboard"
                    label: Translation.tr("Total:")
                    value: root.formatKB(ResourceUsage.swapTotal)
                }
            }
        }

        ColumnLayout {
            anchors.top: parent.top
            spacing: 8

            StyledPopupHeaderRow {
                icon: "planner_review"
                label: "CPU"
            }
            ColumnLayout {
                spacing: 4
                StyledPopupValueRow {
                    icon: "bolt"
                    label: Translation.tr("Load:")
                    value: `${Math.round(ResourceUsage.cpuUsage * 100)}%`
                }
            }
        }

        ColumnLayout {
            visible: GpuUsage.available
            anchors.top: parent.top
            spacing: 8

            StyledPopupHeaderRow {
                icon: "developer_board"
                label: GpuUsage.name
            }
            ColumnLayout {
                spacing: 4
                StyledPopupValueRow {
                    icon: "clock_loader_60"
                    label: Translation.tr("VRAM used:")
                    value: `${GpuUsage.mibToGbString(GpuUsage.memoryUsed)} (${Math.round(GpuUsage.memoryUsedPercentage * 100)}%)`
                }
                StyledPopupValueRow {
                    icon: "check_circle"
                    label: Translation.tr("VRAM free:")
                    value: GpuUsage.mibToGbString(GpuUsage.memoryFree)
                }
                StyledPopupValueRow {
                    icon: "empty_dashboard"
                    label: Translation.tr("VRAM total:")
                    value: GpuUsage.mibToGbString(GpuUsage.memoryTotal)
                }
                StyledPopupValueRow {
                    icon: "bolt"
                    label: Translation.tr("Load:")
                    value: `${Math.round(GpuUsage.utilization * 100)}%`
                }
                StyledPopupValueRow {
                    icon: "thermostat"
                    label: Translation.tr("Temp:")
                    value: `${Math.round(GpuUsage.temperature)} °C`
                }
                StyledPopupValueRow {
                    icon: "power"
                    label: Translation.tr("Power:")
                    value: `${Math.round(GpuUsage.powerDraw)} / ${Math.round(GpuUsage.powerLimit)} W`
                }
                StyledPopupValueRow {
                    icon: "speed"
                    label: Translation.tr("Clock:")
                    value: `${Math.round(GpuUsage.clockGraphics)} MHz`
                }
                StyledPopupValueRow {
                    icon: "mode_fan"
                    label: Translation.tr("Fan:")
                    value: `${Math.round(GpuUsage.fanSpeed)}%`
                }
            }
        }
    }
}
