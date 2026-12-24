import QtQuick
import QtQuick.Layouts
import qs.modules.common
import qs.modules.common.widgets
import qs.services

/** An hour, written or with the arrows. `time` is always "07:30". */
RowLayout {
    id: root
    property string time: "07:30"
    readonly property bool valid: true
    readonly property int minutes: Number(root.time.split(":")[0]) * 60 + Number(root.time.split(":")[1])

    signal edited(string time)

    function set(total: int) {
        const t = (total + 1440) % 1440;
        root.time = `${String(Math.floor(t / 60)).padStart(2, "0")}:${String(t % 60).padStart(2, "0")}`;
        root.edited(root.time);
    }
    spacing: 6

    component Digits: TextInput {
        id: digits
        property int number
        property int step: 1
        property int most: 59
        property int least: 0
        signal typed(int value)
        signal complete()
        property string buffer: ""
        Layout.preferredWidth: 64
        Layout.preferredHeight: 52
        horizontalAlignment: Text.AlignHCenter
        verticalAlignment: Text.AlignVCenter
        readOnly: true
        cursorVisible: false
        activeFocusOnTab: true
        activeFocusOnPress: true
        text: String(digits.number).padStart(2, "0")
        color: digits.activeFocus ? Appearance.colors.colOnPrimaryContainer : Appearance.colors.colOnSurface
        font.family: Appearance.font.family.numbers
        font.pixelSize: 28
        onActiveFocusChanged: buffer = ""
        Keys.onPressed: event => {
            if (event.key === Qt.Key_Up) root.set(root.minutes + digits.step);
            else if (event.key === Qt.Key_Down) root.set(root.minutes - digits.step);
            else if (/^[0-9]$/.test(event.text)) {
                let next = digits.buffer + event.text;
                if (Number(next) > digits.most) next = event.text;
                digits.buffer = next.length >= 2 ? "" : next;
                if (Number(next) >= digits.least) digits.typed(Number(next));
                // "1949" is written in one go
                if (next.length >= 2 || Number(next) * 10 > digits.most) digits.complete();
            } else return;
            event.accepted = true;
        }
        WheelHandler {
            onWheel: event => root.set(root.minutes + (event.angleDelta.y > 0 ? digits.step : -digits.step))
        }
        Rectangle {
            z: -1
            anchors.fill: parent
            radius: Appearance.rounding.small
            color: digits.activeFocus ? Appearance.colors.colPrimaryContainer : Appearance.colors.colSurfaceContainerLow
            border.width: digits.activeFocus ? 2 : 1
            border.color: digits.activeFocus ? Appearance.colors.colPrimary : Appearance.colors.colOutline
        }
    }

    Digits {
        id: hours
        step: 60
        most: DateTime.twelveHours ? 12 : 23
        least: DateTime.twelveHours ? 1 : 0
        readonly property int hour: Math.floor(root.minutes / 60)
        number: DateTime.twelveHours ? (hour + 11) % 12 + 1 : hour
        Accessible.name: Translation.tr("Hour")
        onComplete: minuteDigits.forceActiveFocus(Qt.TabFocusReason)
        onTyped: value => root.set((DateTime.twelveHours ? value % 12 + (hour >= 12 ? 12 : 0) : value) * 60 + root.minutes % 60)
    }
    StyledText {
        text: ":"
        font.pixelSize: 26
        color: Appearance.colors.colOnSurface
    }
    Digits {
        id: minuteDigits
        number: root.minutes % 60
        Accessible.name: Translation.tr("Minutes")
        onTyped: value => root.set(Math.floor(root.minutes / 60) * 60 + value)
    }
    SettingButton {
        visible: DateTime.twelveHours
        buttonText: root.minutes >= 720 ? Translation.locale.pmText : Translation.locale.amText
        onClicked: root.set(root.minutes + 720)
    }
}
