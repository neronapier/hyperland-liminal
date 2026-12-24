pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

/** Which system has to be repaired, and the password of its disk. */
ColumnLayout {
    id: root

    readonly property bool canNext: Repair.ready && !Repair.looking && !Repair.finding
    readonly property string hint: Translation.tr("Nothing is changed yet: it is only looked at.")

    function goNext() {
        Repair.look();
        return true; // It goes on when there is an answer
    }
    function focusFirst() {
        if (Repair.finding)
            return;
        if (secret.visible)
            secret.forceActiveFocus(Qt.TabFocusReason);
        else
            (list.itemAt(Math.max(0, Repair.systems.findIndex(s => s.root === Repair.device))) ?? again).forceActiveFocus(Qt.TabFocusReason);
    }

    Component.onCompleted: if (Repair.systems.length === 0 || !Repair.report)
        Repair.find()
    Connections {
        target: Repair
        function onFindingChanged() {
            if (!Repair.finding)
                Qt.callLater(root.focusFirst);
        }
        function onLookErrorChanged() {
            if (Repair.lookError && secret.visible) {
                secret.forceActiveFocus(Qt.TabFocusReason);
                secret.selectAll();
            }
        }
    }

    spacing: 0

    RowLayout {
        Layout.fillWidth: true
        spacing: 12
        ColumnLayout {
            Layout.fillWidth: true
            spacing: 6
            PageTitle {
                Layout.fillWidth: true
                text: Translation.tr("Which system do you want to repair?")
            }
            StyledText {
                Layout.fillWidth: true
                wrapMode: Text.Wrap
                color: Appearance.colors.colOnSurfaceVariant
                text: Translation.tr("What makes it start will be made again. Your files are not touched, and nothing is formatted.")
            }
        }
        ActionButton {
            id: again
            Layout.alignment: Qt.AlignTop
            symbol: "refresh"
            enabled: !Repair.looking // Turned off while it looks, it would lose the focus ring
            buttonText: Translation.tr("Look again")
            onClicked: if (!Repair.finding)
                Repair.find()
        }
    }

    Flickable {
        id: flick
        Layout.fillWidth: true
        Layout.topMargin: 20
        Layout.preferredHeight: Math.min(contentHeight, 304)
        visible: list.count > 0
        clip: true
        contentHeight: rows.implicitHeight
        boundsBehavior: Flickable.StopAtBounds
        ScrollBar.vertical: StyledScrollBar { policy: flick.contentHeight > flick.height ? ScrollBar.AlwaysOn : ScrollBar.AlwaysOff }

        ColumnLayout {
            id: rows
            width: flick.width - (flick.contentHeight > flick.height ? 14 : 0)
            spacing: 6
            Repeater {
                id: list
                model: Repair.systems
                delegate: AbstractButton {
                    id: option
                    required property var modelData
                    required property int index
                    readonly property bool on: Repair.device === modelData.root
                    readonly property string problem: modelData.busy ? Translation.tr("It is open in another program: eject it in Files")
                        : modelData.broken ? Translation.tr("Its file system is damaged and cannot be opened")
                        : modelData.unfinished ? Translation.tr("Its installation did not finish: install it again") : ""
                    Layout.fillWidth: true
                    implicitHeight: 68
                    enabled: problem === "" && !Repair.looking
                    activeFocusOnTab: on || (Repair.system === null && index === 0)
                    focusPolicy: Qt.StrongFocus
                    Accessible.role: Accessible.RadioButton
                    Accessible.name: `${name.text}. ${detail.text}`
                    checked: on
                    onClicked: {
                        Repair.choose(modelData.root);
                        // With the arrows, the focus stays in the list.
                        if (modelData.locked && focusReason === Qt.MouseFocusReason)
                            Qt.callLater(() => secret.forceActiveFocus(Qt.TabFocusReason));
                    }
                    onActiveFocusChanged: if (activeFocus) {
                        if (y < flick.contentY)
                            flick.contentY = y;
                        else if (y + height > flick.contentY + flick.height)
                            flick.contentY = y + height - flick.height;
                    }
                    function go(by) {
                        for (let i = index + by; i >= 0 && i < list.count; i += by) {
                            const to = list.itemAt(i);
                            if (!to.enabled)
                                continue;
                            to.forceActiveFocus(Qt.TabFocusReason);
                            to.clicked();
                            return;
                        }
                    }
                    Keys.onDownPressed: go(1)
                    Keys.onUpPressed: go(-1)
                    PointingHandInteraction {}

                    background: Rectangle {
                        radius: Appearance.rounding.normal
                        color: option.on ? Appearance.colors.colLayer2 : option.hovered && option.enabled ? Appearance.colors.colLayer1Hover : Appearance.colors.colLayer1
                        border.width: option.visualFocus ? 2 : 0
                        border.color: Appearance.colors.colPrimary
                    }
                    contentItem: RowLayout {
                        spacing: 14
                        Rectangle {
                            Layout.leftMargin: 16
                            implicitWidth: 20
                            implicitHeight: 20
                            radius: 10
                            color: "transparent"
                            opacity: option.problem ? 0.4 : 1
                            border.width: 2
                            border.color: option.on ? Appearance.colors.colPrimary : Appearance.colors.colOnSurfaceVariant
                            Rectangle {
                                anchors.centerIn: parent
                                visible: option.on
                                width: 10
                                height: 10
                                radius: 5
                                color: Appearance.colors.colPrimary
                            }
                        }
                        MaterialSymbol {
                            text: option.modelData.locked ? "lock" : option.modelData.removable ? "usb" : "hard_drive"
                            iconSize: 26
                            color: option.on ? Appearance.colors.colPrimary : Appearance.colors.colOnSurfaceVariant
                        }
                        ColumnLayout {
                            Layout.fillWidth: true
                            Layout.rightMargin: 16
                            spacing: 1
                            StyledText {
                                id: name
                                Layout.fillWidth: true
                                text: [option.modelData.name, option.modelData.computer].filter(t => t).join(" · ")
                                textFormat: Text.PlainText
                                elide: Text.ElideRight
                                color: option.problem ? Appearance.colors.colOnSurfaceVariant : Appearance.colors.colOnSurface
                                font.weight: Font.DemiBold
                            }
                            StyledText {
                                id: detail
                                Layout.fillWidth: true
                                text: [
                                    option.problem,
                                    `${option.modelData.model || Translation.tr("Disk")}, ${option.modelData.root.replace("/dev/", "")} (${Setup.size(option.modelData.size)})`,
                                    option.modelData.last > 0 ? Translation.tr("Last used on %1").arg(Repair.date(option.modelData.last)) : option.modelData.locked ? Translation.tr("Encrypted") : ""
                                ].filter(t => t).join("  ·  ")
                                textFormat: Text.PlainText
                                elide: Text.ElideRight
                                font.pixelSize: Appearance.font.pixelSize.smallie
                                color: Appearance.colors.colOnSurfaceVariant
                            }
                        }
                    }
                }
            }
        }
    }

    ColumnLayout {
        Layout.topMargin: 24
        Layout.maximumWidth: 560
        visible: Repair.system?.locked ?? false
        spacing: 8
        StyledText {
            text: Translation.tr("Password of the disk")
            font.weight: Font.DemiBold
            color: Appearance.colors.colOnSurface
        }
        Field {
            id: secret
            Layout.fillWidth: true
            secret: true
            enabled: !Repair.looking
            Accessible.name: Translation.tr("Password of the disk")
            text: Repair.password
            onTextEdited: {
                Repair.password = text;
                Repair.lookError = "";
            }
        }
        StyledText {
            Layout.fillWidth: true
            text: Translation.tr("The one that it asks for when it is turned on. The recovery key also works, dashes included or not.")
            wrapMode: Text.Wrap
            font.pixelSize: Appearance.font.pixelSize.smallie
            color: Appearance.colors.colOnSurfaceVariant
        }
    }
    RowLayout {
        Layout.topMargin: 16
        visible: Repair.looking
        spacing: 10
        MaterialLoadingIndicator {
            loading: visible
            implicitSize: 26
        }
        StyledText {
            text: Translation.tr("Opening the system and looking at what is wrong…")
            color: Appearance.colors.colOnSurface
        }
    }
    Hint {
        Layout.fillWidth: true
        Layout.topMargin: 16
        kind: "warn"
        text: Repair.lookError || Repair.findError
        textColor: Appearance.colors.colOnSurface
    }

    ColumnLayout { // Nothing to choose, for now or at all
        Layout.fillWidth: true
        Layout.maximumWidth: Infinity // Or that of its widest text would be taken, and it would not be in the middle
        Layout.fillHeight: true
        visible: list.count === 0
        spacing: 10
        Item { Layout.fillHeight: true }
        MaterialLoadingIndicator {
            Layout.alignment: Qt.AlignHCenter
            visible: Repair.finding
            loading: visible
            implicitSize: 48
        }
        MaterialSymbol {
            Layout.alignment: Qt.AlignHCenter
            visible: !Repair.finding
            text: "search_off"
            iconSize: 48
            color: Appearance.colors.colOnSurfaceVariant
        }
        StyledText {
            Layout.alignment: Qt.AlignHCenter
            text: Repair.finding ? Translation.tr("Looking for systems on the disks…") : Translation.tr("No Liminal OS was found")
            color: Appearance.colors.colOnSurface
            font.weight: Font.DemiBold
        }
        StyledText {
            Layout.alignment: Qt.AlignHCenter
            Layout.maximumWidth: 520
            visible: !Repair.finding
            horizontalAlignment: Text.AlignHCenter
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
            text: Translation.tr("Check that its disk is connected and that the firmware sees it, and look again.")
        }
        Item { Layout.fillHeight: true }
    }
    Item { Layout.fillHeight: list.count > 0; visible: list.count > 0 }
}
