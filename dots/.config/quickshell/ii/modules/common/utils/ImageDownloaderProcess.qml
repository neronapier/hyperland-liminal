import QtQuick
import Quickshell
import Quickshell.Io
import qs.modules.common
import qs.modules.common.functions

Process {
    id: root

    signal done(string path, int width, int height);
    required property string filePath;
    required property string sourceUrl;
    property string downloadUserAgent: Config.options?.networking.userAgent ?? ""
    
    readonly property string plainPath: FileUtils.trimFileProtocol(root.filePath)

    running: true
    command: ["bash", "-c", 'mkdir -p "${1%/*}"; [ -f "$1" ] || curl -sSL -g --proto "=http,https" --max-time 60 --max-filesize 50M ${3:+-A "$3"} -o "$1" --url "$2" && file -- "$1"',
        "image", root.plainPath, root.sourceUrl, root.downloadUserAgent]
    stdout: StdioCollector {
        id: imageSizeOutputCollector
        onStreamFinished: {
            const output = imageSizeOutputCollector.text.trim();
            const match = output.match(/(\d+)\s*x\s*(\d+)/);

            if (match) {
                const width = Number(match[1]);
                const height = Number(match[2]);
                root.done(root.filePath, width, height);
            }
        }
    }
}
