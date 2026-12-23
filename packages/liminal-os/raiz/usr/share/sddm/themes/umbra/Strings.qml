import QtQuick

QtObject {
    readonly property bool es: Qt.locale().name.startsWith("es")
    function pick(spanish, english) { return es ? spanish : english; }

    readonly property string password: pick("Contraseña", "Password")
    readonly property string wrong: pick("Contraseña incorrecta", "Incorrect password")
    readonly property string caps: pick("Bloq Mayús está activado", "Caps Lock is on")
    readonly property string checking: pick("Comprobando…", "Checking…")
    readonly property string login: pick("Iniciar sesión", "Log in")
    readonly property string user: pick("Cambiar de usuario", "Switch user")
    readonly property string layout: pick("Distribución del teclado", "Keyboard layout")
    readonly property string session: pick("Escritorio", "Desktop session")
    readonly property string suspend: pick("Suspender", "Suspend")
    readonly property string reboot: pick("Reiniciar", "Restart")
    readonly property string poweroff: pick("Apagar", "Shut down")
}
