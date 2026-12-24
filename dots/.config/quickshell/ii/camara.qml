//@ pragma UseQApplication
//@ pragma AppId liminal-camara
//@ pragma Env QS_NO_RELOAD_POPUP=1
//@ pragma Env QT_QUICK_CONTROLS_STYLE=Basic
//@ pragma Env QT_QUICK_FLICKABLE_WHEEL_DECELERATION=10000

// Cámara. Opened with `liminal camera`.
import QtQuick
import QtQuick.Controls // Before any other, or Qt may start with the Material style
import qs.modules.herramientas

ToolShell {
    target: "camara"
    window: Component { CameraWindow {} }
}
