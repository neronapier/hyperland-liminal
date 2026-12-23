pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Dialogs
import QtQuick.Layouts
import Quickshell
import qs.modules.common
import qs.modules.common.widgets
import qs.modules.common.functions
import qs.services

SettingPage {
    id: root
    title: Translation.tr("Users")
    loading: !status.loaded && status.error.length === 0
    errorSource: change
    error: status.error
    onErrorClosed: change.error = status.error = ""

    readonly property var users: status.result ?? []
    readonly property var me: root.users.find(u => u.me) ?? null
    readonly property var others: root.users.filter(u => !u.me)
    property int version: 0
    property string said

    SystemCommand {
        id: status
        Component.onCompleted: ask(["liminal", "system", "users"])
        onDone: root.version++
    }
    SystemCommand {
        id: change
        onDone: status.ask(["liminal", "system", "users"])
        onFailed: status.ask(["liminal", "system", "users"])
    }

    SettingNotice {
        text: root.said
        icon: "check_circle"
        SettingButton {
            symbol: "close"
            tip: Translation.tr("Close")
            onClicked: root.said = ""
        }
    }

    component Account: SettingGroup {
        id: account
        property var user: null
        SettingRow {
            leading: Avatar {
                size: 56
                photo: account.user?.photo ?? ""
                name: account.user?.realName ?? ""
                version: root.version
            }
            title: account.user?.realName ?? ""
            subtitle: [account.user?.name, account.user?.admin ? Translation.tr("Administrator") : ""].filter(t => t).join(" · ")
            SettingButton {
                buttonText: Translation.tr("Change photo")
                onClicked: {
                    photoDialog.account = account.user.name;
                    photoDialog.open();
                }
            }
            SettingButton {
                visible: !!account.user?.photo
                symbol: "hide_image"
                tip: Translation.tr("Remove the photo")
                onClicked: change.ask(["liminal", "system", "users", "photo", account.user.name])
            }
        }
        SettingRow {
            icon: "badge"
            title: Translation.tr("Name")
            subtitle: account.user?.realName ?? ""
            clickable: true
            onClicked: rename.ask(account.user)
        }
        SettingRow {
            icon: "password"
            title: Translation.tr("Change the password")
            clickable: true
            onClicked: password.ask(account.user)
        }
        SettingSwitch {
            icon: "shield_person"
            title: Translation.tr("Administrator")
            subtitle: Translation.tr("Can install programs and change the computer for everyone")
            enabled: !(account.user?.admin ?? false) || root.users.filter(u => u.admin).length > 1
            checked: account.user?.admin ?? false
            busy: change.busy
            onChanged: on => change.ask(["liminal", "system", "users", "admin", account.user.name, on ? "on" : "off"])
        }
        SettingSwitch {
            icon: "no_encryption"
            title: Translation.tr("Enter without a password")
            subtitle: Translation.tr("On turning on the computer, anyone can see and use this account")
            checked: account.user?.autologin ?? false
            busy: change.busy
            onChanged: on => change.ask(["liminal", "system", "users", "autologin", account.user.name, on ? "on" : "off"])
        }
    }

    Account {
        section: "me"
        user: root.me
    }

    SettingGroup {
        section: "others"
        title: Translation.tr("Other users")
        description: Translation.tr("Each one has their own files, applications and appearance")
        actions: SettingButton {
            symbol: "person_add"
            buttonText: Translation.tr("Add a user")
            onClicked: adding.start()
        }
        StyledText {
            visible: root.others.length === 0
            Layout.fillWidth: true
            Layout.margins: 16
            text: Translation.tr("You are the only one who uses this computer")
            color: Appearance.colors.colOnSurfaceVariant
        }
        Repeater {
            model: ScriptModel { values: root.others; objectProp: "name" }
            SettingRow {
                id: other
                required property var modelData
                leading: Avatar {
                    photo: other.modelData.photo ?? ""
                    name: other.modelData.realName
                    version: root.version
                }
                title: modelData.realName
                subtitle: [modelData.name, modelData.admin ? Translation.tr("Administrator") : ""].filter(t => t).join(" · ")
                clickable: true
                onClicked: details.show(modelData.name)
            }
        }
    }

    FileDialog {
        id: photoDialog
        property string account
        title: Translation.tr("Choose a photo")
        currentFolder: Directories.pictures
        nameFilters: [`${Translation.tr("Images")} (*.png *.jpg *.jpeg *.webp *.gif *.bmp)`]
        onAccepted: change.ask(["liminal", "system", "users", "photo", photoDialog.account, FileUtils.trimFileProtocol(decodeURIComponent(photoDialog.selectedFile))])
    }

    SettingDialog {
        id: details
        property string account
        readonly property var user: root.users.find(u => u.name === details.account) ?? null
        function show(name) {
            details.account = name;
            details.open();
        }
        title: details.user?.realName ?? ""
        showAccept: false
        cancelText: Translation.tr("Close")
        dialogWidth: 560
        onUserChanged: if (details.user === null) details.close()
        Account { user: details.user }
        SettingButton {
            symbol: "person_remove"
            danger: true
            buttonText: Translation.tr("Delete this user")
            onClicked: removing.ask(details.user)
        }
    }

    SettingDialog {
        id: removing
        property var user: null
        function ask(user) {
            removing.user = user;
            files.checked = false;
            removing.open();
        }
        title: Translation.tr("Delete the account of %1?").arg(removing.user?.realName ?? "")
        description: files.checked ? Translation.tr("All their files will be deleted. It cannot be undone.") : Translation.tr("Their files will remain in %1").arg(removing.user?.home ?? "")
        acceptText: Translation.tr("Delete")
        danger: true
        onAccepted: {
            const args = ["liminal", "system", "users", "remove", removing.user.name];
            change.ask(files.checked ? [...args, "--files"] : args);
            removing.close();
        }
        RowLayout {
            Layout.fillWidth: true
            StyledText {
                Layout.fillWidth: true
                text: Translation.tr("Delete their files too")
                color: Appearance.colors.colOnSurface
            }
            StyledSwitch {
                id: files
                activeFocusOnTab: true
                Accessible.name: Translation.tr("Delete their files too")
                FocusRing { radius: height / 2 }
            }
        }
    }

    SettingDialog {
        id: rename
        property var user: null
        function ask(user) {
            rename.user = user;
            rename.error = "";
            newName.text = user.realName;
            rename.open();
        }
        title: Translation.tr("Change the name")
        acceptEnabled: newName.text.trim().length > 0
        busy: renaming.busy
        onOpened: newName.focusInput()
        onAccepted: renaming.ask(["liminal", "system", "users", "name", rename.user.name, newName.text.trim()])
        SystemCommand {
            id: renaming
            onDone: {
                rename.close();
                status.ask(["liminal", "system", "users"]);
            }
            onFailed: error => rename.error = error
        }
        SettingField {
            id: newName
            label: Translation.tr("Name")
            input.maximumLength: 80
            onAccepted: rename.submit()
        }
    }

    SettingDialog {
        id: password
        property var user: null
        readonly property bool mine: password.user?.me ?? false
        function ask(user) {
            password.user = user;
            password.error = "";
            for (const f of [old, fresh, again]) {
                f.text = "";
                f.revealed = false;
            }
            password.open();
        }
        title: password.mine ? Translation.tr("Change the password") : Translation.tr("Password of %1").arg(password.user?.realName ?? "")
        busy: passwording.busy
        acceptEnabled: (!password.mine || old.text.length > 0) && fresh.text.length >= 6 && fresh.text === again.text
        onOpened: (password.mine ? old : fresh).focusInput()
        onAccepted: {
            password.error = "";
            passwording.ask(["liminal", "system", "users", "password", password.user.name], password.mine ? `${old.text}\n${fresh.text}` : fresh.text);
        }
        SystemCommand {
            id: passwording
            onDone: {
                password.close();
                root.said = Translation.tr("The password has been changed");
            }
            onFailed: error => password.error = error
        }
        SettingField {
            id: old
            visible: password.mine
            secret: true
            label: Translation.tr("Current password")
            onAccepted: fresh.focusInput()
        }
        SettingField {
            id: fresh
            secret: true
            label: Translation.tr("New password")
            hint: Translation.tr("At least 6 characters. Several words together are easy to remember and hard to guess.")
            onAccepted: again.focusInput()
        }
        SettingField {
            id: again
            secret: true
            label: Translation.tr("Repeat the new password")
            problem: text.length > 0 && text !== fresh.text && (!input.activeFocus || text.length >= fresh.text.length) ? Translation.tr("They are not the same") : ""
            onAccepted: password.submit()
        }
    }

    SettingDialog {
        id: adding
        property bool typed: false
        function start() {
            fullName.text = account.text = first.text = second.text = "";
            first.revealed = second.revealed = false;
            admin.checked = false;
            adding.typed = false;
            adding.error = "";
            adding.open();
        }
        function suggest(name) {
            const clean = name.normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase().replace(/[^a-z0-9 ]/g, "").trim().split(/\s+/)[0] ?? "";
            return clean.replace(/^[0-9]+/, "").slice(0, 32);
        }
        readonly property bool accountRight: /^[a-z_][a-z0-9_-]{0,31}$/.test(account.text)
        title: Translation.tr("Add a user")
        acceptText: Translation.tr("Create")
        busy: creating.busy
        acceptEnabled: fullName.text.trim().length > 0 && adding.accountRight && first.text.length >= 6 && first.text === second.text
        onOpened: fullName.focusInput()
        onAccepted: {
            adding.error = "";
            const args = ["liminal", "system", "users", "add", account.text, fullName.text.trim()];
            creating.ask(admin.checked ? [...args, "--admin"] : args, first.text);
        }
        SystemCommand {
            id: creating
            onDone: {
                adding.close();
                status.ask(["liminal", "system", "users"]);
            }
            onFailed: error => adding.error = error
        }
        SettingField {
            id: fullName
            label: Translation.tr("Name")
            input.maximumLength: 80
            input.onTextEdited: if (!adding.typed) account.text = adding.suggest(fullName.text)
            onAccepted: account.focusInput()
        }
        SettingField {
            id: account
            label: Translation.tr("Account name")
            hint: Translation.tr("It is also the name of their folder")
            problem: text.length > 0 && !adding.accountRight ? Translation.tr("Only lowercase letters without accents, numbers, - and _") : ""
            input.maximumLength: 32
            input.onTextEdited: adding.typed = true
            onAccepted: first.focusInput()
        }
        SettingField {
            id: first
            secret: true
            label: Translation.tr("Password")
            hint: Translation.tr("At least 6 characters")
            onAccepted: second.focusInput()
        }
        SettingField {
            id: second
            secret: true
            label: Translation.tr("Repeat the password")
            problem: text.length > 0 && text !== first.text && (!input.activeFocus || text.length >= first.text.length) ? Translation.tr("They are not the same") : ""
            onAccepted: adding.submit()
        }
        RowLayout {
            Layout.fillWidth: true
            StyledText {
                Layout.fillWidth: true
                text: Translation.tr("Administrator")
                color: Appearance.colors.colOnSurface
            }
            StyledSwitch {
                id: admin
                activeFocusOnTab: true
                Accessible.name: Translation.tr("Administrator")
                FocusRing { radius: height / 2 }
            }
        }
    }
}
