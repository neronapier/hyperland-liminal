import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import qs.services
import qs.modules.common
import qs.modules.common.widgets

Item {
    id: root

    readonly property string nameProblem: /[:,=\\"]/.test(Setup.fullName) ? Translation.tr("It cannot have : , = \\ or quotes") : ""
    readonly property string userProblem: {
        const u = Setup.user;
        if (u === "")
            return Translation.tr("Choose a name to log in with");
        if (!/^[a-z_][a-z0-9_-]*$/.test(u))
            return Translation.tr("Only lowercase letters without accents, numbers, - and _. It starts with a letter");
        if (u.length > 32)
            return Translation.tr("It is too long");
        if (["root", "bin", "daemon", "mail", "ftp", "http", "nobody", "dbus", "sddm", "polkitd", "avahi", "uuidd", "rtkit", "geoclue", "git", "tss"].includes(u))
            return Translation.tr("The system uses that name");
        return "";
    }
    readonly property string hostProblem: {
        const h = Setup.hostname;
        if (h === "")
            return Translation.tr("Give the computer a name");
        if (!/^[A-Za-z0-9]([A-Za-z0-9-]*[A-Za-z0-9])?$/.test(h))
            return Translation.tr("Only letters without accents, numbers and hyphens in between");
        if (h.length > 63)
            return Translation.tr("It is too long");
        return h.toLowerCase() === "localhost" ? Translation.tr("The system uses that name") : "";
    }
    function check(password, repeat) {
        if (password === "")
            return { ok: false, kind: "warn", text: Translation.tr("Choose a password") };
        if (password.length < 4)
            return { ok: false, kind: "warn", text: Translation.tr("The password is too short") };
        if (repeat === "")
            return { ok: false, kind: "info", text: Translation.tr("Repeat the password") };
        if (password !== repeat)
            return { ok: false, kind: "warn", text: Translation.tr("The passwords are not the same") };
        if (password.length < 8)
            return { ok: true, kind: "info", text: Translation.tr("It works, but 8 characters or more are safer") };
        return { ok: true, kind: "ok", text: Translation.tr("Good password") };
    }
    readonly property var mine: root.check(Setup.password, Setup.passwordRepeat)
    readonly property var admin: Setup.sameRoot ? { ok: true, kind: "ok", text: "" }
        : Setup.rootPassword === "" && Setup.rootRepeat === "" ? { ok: true, kind: "info", text: Translation.tr("Empty: the administrator account stays closed, and you manage the computer with your password") }
        : root.check(Setup.rootPassword, Setup.rootRepeat)
    readonly property bool canNext: !nameProblem && !userProblem && !hostProblem && mine.ok && admin.ok

    function focusFirst() {
        nameField.forceActiveFocus();
    }

    component Question: StyledText {
        Layout.topMargin: 10
        color: Appearance.colors.colOnSurface
    }

    ColumnLayout {
        width: parent.width
        spacing: 6

        Question { text: Translation.tr("What is your name?"); Layout.topMargin: 0 }
        RowLayout {
            spacing: 12
            Field {
                id: nameField
                Layout.preferredWidth: 300
                maximumLength: 60
                placeholderText: Translation.tr("Your full name")
                text: Setup.fullName
                onTextEdited: Setup.fullName = text
            }
            Hint {
                Layout.fillWidth: true
                kind: root.nameProblem ? "warn" : "ok"
                text: root.nameProblem || (Setup.fullName.trim() ? " " : "")
            }
        }
        Question { text: Translation.tr("What name do you want to use to log in?") }
        RowLayout {
            spacing: 12
            Field {
                Layout.preferredWidth: 300
                maximumLength: 40
                placeholderText: Translation.tr("username")
                text: Setup.user
                onTextEdited: {
                    Setup.userEdited = text !== "";
                    Setup.user = text;
                }
            }
            Hint {
                Layout.fillWidth: true
                visible: Setup.user !== "" || Setup.userEdited
                kind: root.userProblem ? "warn" : "ok"
                text: root.userProblem || " "
            }
        }
        Question { text: Translation.tr("What will the computer be called?") }
        RowLayout {
            spacing: 12
            Field {
                Layout.preferredWidth: 300
                maximumLength: 70
                placeholderText: Translation.tr("Computer name")
                text: Setup.hostname
                onTextEdited: {
                    Setup.hostnameEdited = text !== "";
                    Setup.hostname = text;
                }
            }
            Hint {
                Layout.fillWidth: true
                visible: Setup.hostname !== "" || Setup.hostnameEdited
                kind: root.hostProblem ? "warn" : "ok"
                text: root.hostProblem || " "
            }
        }
        Question { text: Translation.tr("Choose a password to protect your account.") }
        RowLayout {
            spacing: 12
            Field {
                Layout.preferredWidth: 300
                secret: true
                maximumLength: 200
                placeholderText: Translation.tr("Password")
                text: Setup.password
                onTextEdited: Setup.password = text
            }
            Field {
                Layout.preferredWidth: 300
                secret: true
                maximumLength: 200
                placeholderText: Translation.tr("Repeat the password")
                text: Setup.passwordRepeat
                onTextEdited: Setup.passwordRepeat = text
            }
            Hint {
                Layout.fillWidth: true
                visible: Setup.password !== "" || Setup.passwordRepeat !== ""
                kind: root.mine.kind
                text: root.mine.text
            }
        }
        Check {
            Layout.topMargin: 12
            text: Translation.tr("Log in without asking for the password")
            checked: Setup.autologin
            onToggled: Setup.autologin = checked
        }
        Check {
            text: Translation.tr("Use the same password for the administrator account")
            checked: Setup.sameRoot
            onToggled: Setup.sameRoot = checked
        }
        RowLayout {
            visible: !Setup.sameRoot
            Layout.topMargin: 2
            spacing: 12
            Field {
                Layout.preferredWidth: 300
                secret: true
                maximumLength: 200
                placeholderText: Translation.tr("Administrator password")
                text: Setup.rootPassword
                onTextEdited: Setup.rootPassword = text
            }
            Field {
                Layout.preferredWidth: 300
                secret: true
                maximumLength: 200
                placeholderText: Translation.tr("Repeat the password")
                text: Setup.rootRepeat
                onTextEdited: Setup.rootRepeat = text
            }
            Hint {
                Layout.fillWidth: true
                kind: root.admin.kind
                text: root.admin.text
            }
        }
    }
}
