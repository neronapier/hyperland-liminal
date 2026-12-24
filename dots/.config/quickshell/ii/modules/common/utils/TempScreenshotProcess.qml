import QtQuick
import Quickshell
import Quickshell.Io
import qs.modules.common

Process {
    id: screenshotProc
    running: true
    property string screenshotDir: Directories.screenshotTemp
    required property ShellScreen screen
    property string screenshotPath: `${screenshotDir}/image-${screen.name}`
    // Straight to grim: it is what the user waits for after pressing the keys. `Directories` has made the folder
    // Without compressing: that takes longer than everything else, and the file does not leave the memory
    command: ["grim", "-l", "0", "-o", screen.name, screenshotPath]
}
