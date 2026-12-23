import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets

/** A line that says whether something is right, and if not what to do. `kind`: ok, warn, info or danger. */
RowLayout {
    id: root
    property string kind: "info"
    property string text: ""
    property color textColor: kind === "danger" ? Appearance.colors.colError : Appearance.colors.colOnSurfaceVariant
    visible: text !== ""
    spacing: 8

    MaterialSymbol {
        Layout.alignment: Qt.AlignTop
        text: ({ ok: "check_circle", warn: "error", info: "info", danger: "warning" })[root.kind]
        fill: 1
        iconSize: Appearance.font.pixelSize.larger
        color: root.kind === "danger" ? Appearance.colors.colError : root.kind === "ok" ? Appearance.colors.colPrimary : root.kind === "warn" ? Appearance.colors.colTertiary : Appearance.colors.colOnSurfaceVariant
    }
    StyledText {
        Layout.fillWidth: true
        text: root.text
        textFormat: Text.PlainText // It can quote the label of a disk
        color: root.textColor
        font.pixelSize: Appearance.font.pixelSize.smallie
        lineHeight: 1.1
        wrapMode: Text.Wrap
    }
}
