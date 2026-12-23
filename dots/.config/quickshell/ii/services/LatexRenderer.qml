pragma Singleton
pragma ComponentBehavior: Bound

import qs.modules.common
import QtQuick
import Quickshell
import Quickshell.Io

/**
 * Renders LaTeX snippets with MicroTeX.
 * For every request:
 *   1. Hash it
 *   2. Check if the hash is already processed
 *   3. If not, render it with MicroTeX and mark as processed
 */
Singleton {
    id: root
    
    readonly property var renderPadding: 4 // This is to prevent cutoff in the rendered images

    property list<string> processedHashes: []
    property var processedExpressions: ({})
    property var renderedImagePaths: ({})
    property string microtexBinaryDir: "/opt/MicroTeX"
    property string microtexBinaryName: "LaTeX"
    property string latexOutputPath: Directories.latexOutput

    signal renderFinished(string hash, string imagePath)

    /**
    * Requests rendering of a LaTeX expression.
    * Returns the [hash, isNew]
    */
    function requestRender(expression) {
        // 1. Hash it and initialize necessary variables
        const hash = Qt.md5(expression)
        const imagePath = `${latexOutputPath}/${hash}.svg`
        
        // 2. Check if the hash is already processed
        if (processedHashes.includes(hash)) {
            // console.log("Already processed: " + hash)
            renderFinished(hash, imagePath)
            return [hash, false]
        } else {
            root.processedHashes.push(hash)
            root.processedExpressions[hash] = expression
            // console.log("Rendering expression: " + expression)
        }

        // 3. If not, render it with MicroTeX and mark as processed
        // console.log(`[LatexRenderer] Rendering expression: ${expression} with hash: ${hash}`)
        // console.log(`                to file: ${imagePath}`)
        renderProcess.createObject(root, { hash: hash, imagePath: imagePath, expression: expression })
        return [hash, true]
    }

    // The expression is written by the AI: neither QML nor a shell must read it
    Component {
        id: renderProcess
        Process {
            id: microtex
            required property string hash
            required property string imagePath
            required property string expression
            running: true
            workingDirectory: root.microtexBinaryDir
            command: [
                `${root.microtexBinaryDir}/${root.microtexBinaryName}`, "-headless",
                `-input=${microtex.expression}`,
                `-output=${microtex.imagePath}`,
                `-textsize=${Appearance.font.pixelSize.normal}`,
                `-padding=${root.renderPadding}`,
                `-foreground=${Appearance.colors.colOnLayer1}`,
                "-maxwidth=0.85"
            ]
            onExited: {
                root.renderedImagePaths[microtex.hash] = microtex.imagePath;
                root.renderFinished(microtex.hash, microtex.imagePath);
                microtex.destroy();
            }
        }
    }
}
