//@ pragma UseQApplication
//@ pragma AppId liminal-imagenes
//@ pragma Env QS_NO_RELOAD_POPUP=1
//@ pragma Env QT_QUICK_CONTROLS_STYLE=Basic
//@ pragma Env QT_QUICK_FLICKABLE_WHEEL_DECELERATION=10000

// Imágenes: shows pictures and typefaces. Opened with `liminal view <file>`.
import QtQuick
import QtQuick.Controls // Before any other, or Qt may start with the Material style
import qs.modules.herramientas
import qs.modules.visor

ToolShell {
    target: "visor"
    single: false
    window: Component { ViewerWindow {} }
}
