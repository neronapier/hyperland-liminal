pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import QtQuick.Window
import Quickshell
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import qs.modules.settings.system
import qs.services

/** Everything about a program, with what can be done with it. */
StyledFlickable {
    id: root
    required property var program
    readonly property var info: command.result ?? root.program
    readonly property bool installed: root.info.installed.length > 0
    readonly property bool working: Programs.busy && (Programs.job.packages ?? []).includes(root.program.package)
    /** `byId` answers nothing until the list is read, and does not say when that happens: the list does. */
    readonly property var entry: root.info.desktop && DesktopEntries.applications.values.length > 0 ? DesktopEntries.byId(root.info.desktop.replace(/\.desktop$/, "")) : null
    readonly property var shots: (root.info.screenshots ?? []).filter(s => !root.broken.includes(s.small))
    property var broken: []

    signal back()
    signal installAsked(var program)
    signal removeAsked(var program)

    function reload() {
        command.ask(["liminal", "apps", "show", "--id", root.program.id, "--", root.program.package]);
    }
    onProgramChanged: {
        command.result = null;
        root.broken = [];
        root.contentY = 0;
        root.reload();
    }
    Component.onCompleted: back.forceActiveFocus()
    /** It has been decided not to install it. */
    function installDeclined() {
        installButton.forceActiveFocus(installButton.reached ? Qt.TabFocusReason : Qt.OtherFocusReason);
    }
    Connections {
        target: Programs
        function onChanged() { root.reload(); }
    }
    SystemCommand { id: command }

    clip: true
    contentHeight: column.implicitHeight + 64

    readonly property Item focused: Window.activeFocusItem
    onFocusedChanged: {
        for (let i = root.focused; i; i = i.parent) {
            if (i !== column) continue;
            const y = root.focused.mapToItem(root.contentItem, 0, 0).y;
            if (y < root.contentY + 12) root.contentY = Math.max(0, y - 28);
            else if (y + root.focused.height > root.contentY + root.height - 12)
                root.contentY = Math.min(root.contentHeight - root.height, y + root.focused.height - root.height + 28);
            return;
        }
    }

    ColumnLayout {
        id: column
        y: 16
        anchors.horizontalCenter: parent.horizontalCenter
        width: Math.min(root.width - 56, 860)
        spacing: 22

        SettingButton {
            id: back
            Layout.leftMargin: -8
            symbol: "arrow_back"
            tip: Translation.tr("Back")
            onClicked: root.back()
        }

        GridLayout {
            Layout.fillWidth: true
            columns: root.width < 620 ? 1 : 2
            columnSpacing: 20
            rowSpacing: 16
            RowLayout {
                Layout.fillWidth: true
                spacing: 20
                ProgramIcon {
                    icon: root.info.icon
                    name: root.info.name
                    program: root.info.id.length > 0
                    size: 88
                }
                ColumnLayout {
                    Layout.fillWidth: true
                    spacing: 3
                    PageTitle {
                        text: root.info.name
                        wrapMode: Text.Wrap
                        maximumLineCount: 2
                    }
                    StyledText {
                        Layout.fillWidth: true
                        text: root.info.summary
                        textFormat: Text.PlainText
                        wrapMode: Text.Wrap
                        maximumLineCount: 3
                        elide: Text.ElideRight
                        color: Appearance.colors.colOnSurface
                    }
                    StyledText {
                        Layout.fillWidth: true
                        visible: text.length > 0
                        text: root.info.developer ?? ""
                        textFormat: Text.PlainText
                        font.pixelSize: Appearance.font.pixelSize.smallie
                        color: Appearance.colors.colOnSurfaceVariant
                        elide: Text.ElideRight
                    }
                }
            }
            RowLayout {
                Layout.fillWidth: false
                spacing: 8
                SettingButton {
                    visible: root.installed && !(root.info.vital ?? false)
                    danger: true
                    buttonText: Translation.tr("Remove")
                    enabled: !Programs.busy
                    onClicked: root.removeAsked(root.info)
                }
                SettingButton {
                    visible: root.installed && root.entry !== null
                    primary: true
                    implicitHeight: 40
                    buttonText: Translation.tr("Open")
                    onClicked: root.entry.execute()
                }
                SettingButton {
                    id: installButton
                    property bool reached: false // With the keyboard
                    visible: !root.installed
                    primary: true
                    implicitHeight: 40
                    symbol: root.working ? "" : "download"
                    buttonText: root.working ? Translation.tr("Installing…") : Translation.tr("Install")
                    enabled: !Programs.busy
                    onClicked: {
                        installButton.reached = installButton.visualFocus;
                        root.forceActiveFocus(); // The button is turned off, and the keyboard would jump to the next thing
                        root.installAsked(root.info);
                    }
                }
            }
        }

        StyledText {
            visible: root.info.vital ?? false
            Layout.fillWidth: true
            text: Translation.tr("It is part of the system and cannot be removed.")
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
        }

        // The facts that decide whether to install it
        Rectangle {
            Layout.fillWidth: true
            implicitHeight: facts.implicitHeight + 32
            radius: Appearance.rounding.normal
            color: Appearance.colors.colSurfaceContainerHigh
            GridLayout {
                id: facts
                anchors { left: parent.left; right: parent.right; verticalCenter: parent.verticalCenter; margins: 20 }
                columns: root.width < 620 ? 2 : 4
                uniformCellWidths: true
                columnSpacing: 16
                rowSpacing: 14
                Repeater {
                    model: [
                        { name: Translation.tr("To download"), value: Programs.size(root.info.download) },
                        { name: Translation.tr("On disk"), value: Programs.size(root.info.size) },
                        { name: Translation.tr("Version"), value: (root.info.version || root.info.installed).replace(/^\d+:/, "").replace(/-[\d.]+$/, "") },
                        { name: Translation.tr("License"), value: root.info.license ?? "" }
                    ].filter(f => f.value.length > 0)
                    ColumnLayout {
                        id: fact
                        required property var modelData
                        Layout.fillWidth: true
                        Layout.alignment: Qt.AlignTop
                        spacing: 1
                        StyledText {
                            text: fact.modelData.name
                            font.pixelSize: Appearance.font.pixelSize.smallie
                            color: Appearance.colors.colOnSurfaceVariant
                        }
                        StyledText {
                            Layout.fillWidth: true
                            text: fact.modelData.value
                            textFormat: Text.PlainText
                            font.weight: Font.Medium
                            color: Appearance.colors.colOnSurface
                            elide: Text.ElideRight
                        }
                    }
                }
            }
        }

        ListView {
            id: gallery
            visible: root.shots.length > 0
            Layout.fillWidth: true
            implicitHeight: Math.min(300, root.height * 0.5)
            orientation: ListView.Horizontal
            spacing: 12
            clip: true
            boundsBehavior: Flickable.StopAtBounds
            model: root.shots
            keyNavigationEnabled: true
            activeFocusOnTab: true
            highlightMoveDuration: 0
            Keys.onReturnPressed: viewer.show(gallery.currentIndex)
            Keys.onEnterPressed: viewer.show(gallery.currentIndex)
            Keys.onSpacePressed: viewer.show(gallery.currentIndex)
            Accessible.name: Translation.tr("Screenshots")
            delegate: Rectangle {
                id: shot
                required property var modelData
                required property int index
                height: gallery.height
                // The place is reserved, so nothing moves when it arrives.
                width: Math.min(gallery.width, height * (modelData.height > 0 ? modelData.width / modelData.height : image.status === Image.Ready ? image.implicitWidth / image.implicitHeight : 16 / 9))
                radius: Appearance.rounding.normal
                color: Appearance.colors.colSurfaceContainerHigh
                clip: true
                MaterialSymbol {
                    anchors.centerIn: parent
                    visible: image.status !== Image.Ready
                    text: "image"
                    iconSize: 36
                    color: Appearance.colors.colOnSurfaceVariant
                }
                Image {
                    id: image
                    anchors.fill: parent
                    asynchronous: true
                    source: shot.modelData.small
                    sourceSize.height: 600
                    fillMode: Image.PreserveAspectFit
                    opacity: status === Image.Ready ? 1 : 0
                    Behavior on opacity {
                        NumberAnimation { duration: Appearance.timed(180); easing.type: Easing.OutCubic }
                    }
                    onStatusChanged: if (status === Image.Error) root.broken = [...root.broken, shot.modelData.small]
                }
                MouseArea {
                    anchors.fill: parent
                    cursorShape: Qt.PointingHandCursor
                    onClicked: {
                        gallery.currentIndex = shot.index;
                        viewer.show(shot.index);
                    }
                }
                FocusRing {
                    target: gallery
                    visible: gallery.activeFocus && shot.ListView.isCurrentItem
                    anchors.margins: 0
                    radius: shot.radius
                }
            }
        }

        ColumnLayout {
            visible: (root.info.description ?? []).length > 0
            Layout.fillWidth: true
            Layout.maximumWidth: 720
            spacing: 10
            Repeater {
                model: root.info.description ?? []
                StyledText {
                    required property string modelData
                    Layout.fillWidth: true
                    text: modelData
                    textFormat: Text.PlainText
                    wrapMode: Text.Wrap
                    lineHeight: 1.25
                    color: Appearance.colors.colOnSurface
                }
            }
        }

        StyledText {
            visible: (root.info.with ?? []).length > 0
            Layout.fillWidth: true
            Layout.maximumWidth: 720
            text: Translation.tr("It also includes: %1").replace("%1", (root.info.with ?? []).join(", "))
            textFormat: Text.PlainText
            wrapMode: Text.Wrap
            color: Appearance.colors.colOnSurfaceVariant
        }

        SettingButton {
            visible: (root.info.homepage ?? "").length > 0
            symbol: "open_in_new"
            buttonText: Translation.tr("Website")
            onClicked: StringUtils.openWebLink(root.info.homepage)
        }
    }

    Popup {
        id: viewer
        property int index: 0
        function show(i: int) {
            viewer.index = i;
            viewer.open();
        }
        function step(by: int) {
            viewer.index = Math.max(0, Math.min(root.shots.length - 1, viewer.index + by));
        }
        parent: Overlay.overlay
        anchors.centerIn: parent
        width: parent?.width ?? 0
        height: parent?.height ?? 0
        padding: 0
        modal: true
        focus: true
        closePolicy: Popup.CloseOnEscape
        Overlay.modal: Rectangle { color: Appearance.m3colors.m3scrim; opacity: 0.8 }
        background: Item {}
        enter: Transition {
            NumberAnimation { property: "opacity"; from: 0; to: 1; duration: Appearance.timed(140); easing.type: Easing.OutCubic }
        }
        exit: Transition {
            NumberAnimation { property: "opacity"; to: 0; duration: Appearance.timed(100); easing.type: Easing.OutCubic }
        }
        contentItem: FocusScope {
            focus: true
            Keys.onLeftPressed: viewer.step(-1)
            Keys.onRightPressed: viewer.step(1)
            MouseArea {
                anchors.fill: parent
                onClicked: viewer.close()
            }
            Image {
                anchors.fill: parent
                anchors.margins: 64
                asynchronous: true
                retainWhileLoading: true
                source: viewer.visible ? root.shots[viewer.index]?.large ?? "" : ""
                fillMode: Image.PreserveAspectFit
                mipmap: true
            }
            ViewerButton {
                visible: viewer.index > 0
                anchors { left: parent.left; verticalCenter: parent.verticalCenter }
                symbol: "chevron_left"
                tip: Translation.tr("Previous")
                onClicked: viewer.step(-1)
            }
            ViewerButton {
                visible: viewer.index < root.shots.length - 1
                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                symbol: "chevron_right"
                tip: Translation.tr("Next")
                onClicked: viewer.step(1)
            }
            ViewerButton {
                anchors { right: parent.right; top: parent.top }
                symbol: "close"
                tip: Translation.tr("Close")
                onClicked: viewer.close()
            }
        }
    }

    component ViewerButton: SettingButton {
        anchors.margins: 12
        implicitWidth: 40
        implicitHeight: 40
        colBackground: Appearance.colors.colSurfaceContainerHigh
    }
}
