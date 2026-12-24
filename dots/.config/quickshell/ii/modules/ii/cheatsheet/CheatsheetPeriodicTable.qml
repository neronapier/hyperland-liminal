import "periodic_table.js" as PTable
import QtQuick
import Quickshell

Item {
    id: root
    LayoutMirroring.enabled: false // It is the same table in every language
    LayoutMirroring.childrenInherit: true
    readonly property var elements: PTable.elements
    readonly property var series: PTable.series
    property real spacing: 6
    // 18 columns; 9 rows and a gap, below the tabs
    readonly property var screen: QsWindow.window?.screen
    readonly property real side: Math.min(70, Math.floor(((screen?.width ?? 1600) - 100) / 18 - spacing), Math.floor(((screen?.height ?? 900) - 220) / 9 - spacing))
    implicitWidth: mainLayout.implicitWidth
    implicitHeight: mainLayout.implicitHeight

    Column {
        id: mainLayout
        anchors.centerIn: parent
        spacing: root.spacing

        Repeater { // Main table rows
            model: root.elements
            
            delegate: Row { // Table cells
                id: tableRow
                spacing: root.spacing
                required property var modelData
                
                Repeater {
                    model: tableRow.modelData
                    delegate: ElementTile {
                        required property var modelData
                        element: modelData
                        side: root.side
                    }

                }
            }
            
        }

        Item {
            id: gap
            implicitHeight: 20
        }

        Repeater { // Main table rows
            model: root.series
            
            delegate: Row { // Table cells
                id: seriesTableRow
                spacing: root.spacing
                required property var modelData
                
                Repeater {
                    model: seriesTableRow.modelData
                    delegate: ElementTile {
                        required property var modelData
                        element: modelData
                        side: root.side
                    }

                }
            }
            
        }
    }
    
}