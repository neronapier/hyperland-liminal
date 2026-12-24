import QtQuick

QtObject {
    readonly property string name: Qt.locale().name
    readonly property var words: all[name] ?? all[name.split("_")[0]] ?? all[({ pt: "pt_BR", zh: "zh_CN" })[name.split("_")[0]]] ?? all.en

    readonly property string password: words[0]
    readonly property string wrong: words[1]
    readonly property string caps: words[2]
    readonly property string checking: words[3]
    readonly property string login: words[4]
    readonly property string user: words[5]
    readonly property string layout: words[6]
    readonly property string session: words[7]
    readonly property string suspend: words[8]
    readonly property string reboot: words[9]
    readonly property string poweroff: words[10]

    readonly property string dateFormat: ({
        en: "dddd, MMMM d", es: "dddd, d 'de' MMMM", pt: "dddd, d 'de' MMMM", de: "dddd, d. MMMM", he: "dddd, d 'ב'MMMM",
        ja: "M月d日 dddd", zh: "M月d日 dddd", tr: "d MMMM dddd", fr: "dddd d MMMM", it: "dddd d MMMM"
    })[name.split("_")[0]] ?? "dddd, d MMMM"

    // In the order of the properties
    readonly property var all: ({
        en: ["Password", "Incorrect password", "Caps Lock is on", "Checking…", "Log in", "Switch user", "Keyboard layout", "Desktop session", "Suspend", "Restart", "Shut down"],
        es: ["Contraseña", "Contraseña incorrecta", "Bloq Mayús está activado", "Comprobando…", "Iniciar sesión", "Cambiar de usuario", "Distribución del teclado", "Escritorio", "Suspender", "Reiniciar", "Apagar"],
        de: ["Passwort", "Falsches Passwort", "Feststelltaste ist aktiv", "Wird geprüft…", "Anmelden", "Benutzer wechseln", "Tastaturbelegung", "Desktop-Sitzung", "Bereitschaft", "Neu starten", "Herunterfahren"],
        fr: ["Mot de passe", "Mot de passe incorrect", "Verr. Maj est activé", "Vérification…", "Se connecter", "Changer d'utilisateur", "Disposition du clavier", "Session de bureau", "Mettre en veille", "Redémarrer", "Éteindre"],
        he: ["סיסמה", "סיסמה שגויה", "‏Caps Lock פעיל", "בודק…", "כניסה", "החלף משתמש", "פריסת מקלדת", "סביבת שולחן עבודה", "שינה", "הפעל מחדש", "כבה"],
        id: ["Kata sandi", "Kata sandi salah", "Caps Lock aktif", "Memeriksa…", "Masuk", "Ganti pengguna", "Tata letak keyboard", "Sesi desktop", "Tidur", "Mulai ulang", "Matikan"],
        it: ["Password", "Password errata", "Bloc Maiusc è attivo", "Verifica…", "Accedi", "Cambia utente", "Layout della tastiera", "Sessione desktop", "Sospendi", "Riavvia", "Spegni"],
        ja: ["パスワード", "パスワードが違います", "Caps Lockがオンです", "確認中…", "ログイン", "ユーザーを切り替え", "キーボードレイアウト", "デスクトップセッション", "スリープ", "再起動", "シャットダウン"],
        pt_BR: ["Senha", "Senha incorreta", "Caps Lock está ativado", "Verificando…", "Entrar", "Trocar de usuário", "Layout do teclado", "Sessão da área de trabalho", "Suspender", "Reiniciar", "Desligar"],
        ru: ["Пароль", "Неверный пароль", "Включён Caps Lock", "Проверка…", "Войти", "Сменить пользователя", "Раскладка клавиатуры", "Сеанс рабочего стола", "Сон", "Перезагрузить", "Выключить"],
        tr: ["Parola", "Parola yanlış", "Caps Lock açık", "Denetleniyor…", "Oturum aç", "Kullanıcı değiştir", "Klavye düzeni", "Masaüstü oturumu", "Uyku", "Yeniden başlat", "Kapat"],
        uk: ["Пароль", "Неправильний пароль", "Увімкнено Caps Lock", "Перевірка…", "Увійти", "Змінити користувача", "Розкладка клавіатури", "Сеанс стільниці", "Сон", "Перезавантажити", "Вимкнути"],
        vi: ["Mật khẩu", "Sai mật khẩu", "Caps Lock đang bật", "Đang kiểm tra…", "Đăng nhập", "Đổi người dùng", "Bố cục bàn phím", "Phiên màn hình nền", "Ngủ", "Khởi động lại", "Tắt máy"],
        zh_CN: ["密码", "密码错误", "大写锁定已打开", "正在验证…", "登录", "切换用户", "键盘布局", "桌面会话", "睡眠", "重启", "关机"]
    })
}
