import qs.modules.common
import qs.modules.common.widgets
import QtQuick
import Quickshell

RippleButton {
    id: button

    required default property Item content
    property bool extraActiveCondition: false
    property string tip: ""

    implicitHeight: Math.max(content.implicitHeight, 26, content.implicitHeight)
    implicitWidth: implicitHeight
    contentItem: content
    Accessible.name: button.tip

    PopupToolTip {
        extraVisibleCondition: button.tip.length > 0
        text: button.tip
        anchorEdges: Config.options.bar.vertical ? (Config.options.bar.bottom ? Edges.Left : Edges.Right) : (Config.options.bar.bottom ? Edges.Top : Edges.Bottom)
    }

}
