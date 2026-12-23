import QtQuick
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

RowLayout {
    id: root
    readonly property string problem: !Setup.encrypt ? ""
        : Setup.encryptPassword.length < 8 ? Translation.tr("At least 8 characters")
        : Setup.encryptRepeat === "" ? Translation.tr("Repeat the password")
        : Setup.encryptPassword !== Setup.encryptRepeat ? Translation.tr("They are not the same") : ""

    spacing: 10

    Check {
        id: check
        Layout.leftMargin: 6
        text: Translation.tr("Encrypt the system")
        checked: Setup.encrypt
        onToggled: {
            Setup.encrypt = checked;
            if (checked) {
                first.forceActiveFocus();
            } else {
                Setup.encryptPassword = "";
                Setup.encryptRepeat = "";
            }
            Setup.replan();
        }
    }
    Field {
        id: first
        visible: Setup.encrypt
        Layout.preferredWidth: 230
        secret: true
        placeholderText: Translation.tr("Disk password")
        text: Setup.encryptPassword
        onTextEdited: Setup.encryptPassword = text
    }
    Field {
        visible: Setup.encrypt
        Layout.preferredWidth: 230
        secret: true
        placeholderText: Translation.tr("Repeat the password")
        text: Setup.encryptRepeat
        onTextEdited: Setup.encryptRepeat = text
    }
    Hint {
        Layout.fillWidth: true
        visible: Setup.encrypt
        kind: root.problem ? "warn" : "ok"
        text: root.problem || Translation.tr("It will be asked every time the computer starts")
    }
    StyledText {
        Layout.fillWidth: true
        visible: !Setup.encrypt
        text: Translation.tr("Without the password, nobody can read the disk even if it is stolen.")
        font.pixelSize: Appearance.font.pixelSize.smallie
        color: Appearance.colors.colOnSurfaceVariant
        elide: Text.ElideRight
    }
}
