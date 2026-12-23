import QtQuick
import Quickshell
import Quickshell.Io
import qs.modules.common

Process {
    id: screenshotProc
    running: true
    property string screenshotDir: Directories.screenshotTemp
    required property ShellScreen screen
    // 0-9. Compressing takes longer than everything else, so only ask for it if the file goes over the network
    property int compression: 0
    property string screenshotPath: `${screenshotDir}/image-${screen.name}`
    // Straight to grim: it is what the user waits for after pressing the keys. `Directories` has made the folder
    command: ["grim", "-l", `${compression}`, "-o", screen.name, screenshotPath]
}
