//@ pragma UseQApplication
//@ pragma AppId liminal-compartir
//@ pragma Env QS_NO_RELOAD_POPUP=1
//@ pragma Env QT_QUICK_CONTROLS_STYLE=Basic
//@ pragma Env QT_QUICK_FLICKABLE_WHEEL_DECELERATION=10000

// What to share when a program asks for the screen. Started by `liminal share`.
import QtQuick
import QtQuick.Controls // Before any other, or Qt may start with the Material style
import qs.modules.herramientas

ToolShell {
    target: "compartir"
    window: Component { ShareWindow {} }
}
