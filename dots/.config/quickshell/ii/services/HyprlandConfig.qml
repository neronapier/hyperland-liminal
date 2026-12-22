pragma Singleton
pragma ComponentBehavior: Bound

import QtQuick
import Quickshell
import Quickshell.Hyprland

import qs.modules.common
import qs.modules.common.functions

/**
 * Configs Hyprland
 */
Singleton {
    id: root
    
    signal reloaded()

    readonly property string shellOverridesPath: FileUtils.trimFileProtocol(`${Directories.config}/hypr/hyprland/shellOverrides/main.lua`)

    function configure(args: list<string>) {
        Quickshell.execDetached(["liminal", "hyprconfig", "--file", root.shellOverridesPath, ...args])
    }

    function set(key: string, value: var) {
        root.configure(["--set", key, `${value}`])
    }

    function setMany(entries: var) {
        root.configure([].concat(...Object.keys(entries).map(key => ["--set", key, `${entries[key]}`])))
    }

    function reset(key: string) {
        root.configure(["--reset", key])
    }

    function resetMany(keys: list<string>) {
        root.configure([].concat(...keys.map(key => ["--reset", key])))
    }

    Connections {
        target: Hyprland

        function onRawEvent(event) {
            if (event.name == "configreloaded") {
                root.reloaded()
            }
        }
    }
}
