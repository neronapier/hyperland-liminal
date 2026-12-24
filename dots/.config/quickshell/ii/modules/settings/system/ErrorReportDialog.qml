import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** The report of errors, to read it and take out whatever before saving it. What is saved is what is seen. */
SettingDialog {
    id: root
    signal saved(string path)
    /** Who writes it and who saves it. */
    property var writer: ["liminal", "system", "report"]
    property var saver: ["liminal", "system", "report", "save"]
    property string waiting: Translation.tr("Looking for what has failed…")
    readonly property bool gathering: gather.busy

    function start() {
        text.text = "";
        root.error = "";
        root.open();
        gather.ask(root.writer, "", report => {
            text.text = report ?? "";
            text.cursorPosition = 0;
            area.contentY = 0;
            text.forceActiveFocus();
        });
    }

    title: Translation.tr("Error report")
    description: Translation.tr("Names, addresses, networks, serial numbers and passwords have been taken out. Read it before giving it to anybody: you can delete whatever you want.")
    dialogWidth: 860
    busy: saving.busy
    acceptEnabled: !root.gathering && text.text.trim().length > 0
    onAccepted: saving.ask(root.saver, text.text, answer => {
        root.saved(answer.path);
        root.close();
    })

    SystemCommand {
        id: gather
        onFailed: error => root.error = error
    }
    SystemCommand {
        id: saving
        onFailed: error => root.error = error
    }

    Rectangle {
        Layout.fillWidth: true
        implicitHeight: Math.max(180, (root.parent?.height ?? 700) - 330)
        radius: Appearance.rounding.normal
        color: Appearance.colors.colSurfaceContainerLow
        border.width: text.activeFocus ? 2 : 1
        border.color: text.activeFocus ? Appearance.colors.colPrimary : Appearance.colors.colOutlineVariant

        ColumnLayout {
            anchors.centerIn: parent
            visible: root.gathering
            spacing: 12
            MaterialLoadingIndicator {
                Layout.alignment: Qt.AlignHCenter
                loading: visible
            }
            StyledText {
                text: root.waiting
                color: Appearance.colors.colOnSurfaceVariant
            }
        }
        StyledFlickable {
            id: area
            anchors { fill: parent; margins: 4 }
            visible: !root.gathering
            clip: true
            contentWidth: width
            contentHeight: text.implicitHeight
            ScrollBar.vertical: StyledScrollBar {}

            StyledTextArea {
                id: text
                width: area.width
                padding: 12
                leftPadding: Translation.rightToLeft ? 18 : 12
                rightPadding: Translation.rightToLeft ? 12 : 18
                wrapMode: TextEdit.WrapAtWordBoundaryOrAnywhere
                textFormat: TextEdit.PlainText
                selectByMouse: true
                background: null
                color: Appearance.colors.colOnSurface
                font.family: Appearance.font.family.monospace
                font.pixelSize: Appearance.font.pixelSize.smaller
                Accessible.name: root.title
                KeyNavigation.priority: KeyNavigation.BeforeItem
                Keys.onTabPressed: event => {
                    event.accepted = true;
                    nextItemInFocusChain().forceActiveFocus(Qt.TabFocusReason);
                }
                Keys.onBacktabPressed: event => {
                    event.accepted = true;
                    nextItemInFocusChain(false).forceActiveFocus(Qt.BacktabFocusReason);
                }
                // What is being written stays in sight.
                onCursorRectangleChanged: {
                    if (!activeFocus) return;
                    if (cursorRectangle.y < area.contentY) area.contentY = Math.max(0, cursorRectangle.y - 12);
                    else if (cursorRectangle.y + cursorRectangle.height > area.contentY + area.height)
                        area.contentY = cursorRectangle.y + cursorRectangle.height - area.height + 12;
                }
            }
        }
    }
}
