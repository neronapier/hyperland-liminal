pragma ComponentBehavior: Bound

import qs.services
import qs.modules.common
import qs.modules.common.functions
import qs.modules.common.widgets
import QtQuick
import QtQuick.Layouts
import Quickshell

// Notes:
// We deal with keybinds being numbered 1, 2, etc by discarding 2+, keeping 1 and replacing it with a generic "<Number>"
Column {
    id: root
    required property string categoryName
    readonly property bool isCategorized: categoryName?.length > 0
    property int maxBindWidth: 0
    property real fit: 1 // Reduces the letters and the gaps
    property real columnSpacing: 12 * fit
    property real titleSpacing: 7

    // Excellent symbol explaination and source :
    // http://xahlee.info/comp/unicode_computing_symbols.html
    // https://www.nerdfonts.com/cheat-sheet
    property var macSymbolMap: ({
        "Ctrl": "󰘴",
        "Alt": "󰘵",
        "Shift": "󰘶",
        "Space": "󱁐",
        "Tab": "↹",
        "Equal": "󰇼",
        "Minus": "",
        "Print": "",
        "BackSpace": "󰭜",
        "Delete": "⌦",
        "Return": "󰌑",
        "Period": ".",
        "Escape": "⎋"
      })
    property var functionSymbolMap: ({
        "F1":  "󱊫",
        "F2":  "󱊬",
        "F3":  "󱊭",
        "F4":  "󱊮",
        "F5":  "󱊯",
        "F6":  "󱊰",
        "F7":  "󱊱",
        "F8":  "󱊲",
        "F9":  "󱊳",
        "F10": "󱊴",
        "F11": "󱊵",
        "F12": "󱊶",
    })

    property var mouseSymbolMap: ({
        "mouse_up": "󱕐",
        "mouse_down": "󱕑",
        "mouse:272": "L󰍽",
        "mouse:273": "R󰍽",
        "Scroll ↑/↓": "󱕒",
        "Page_↑/↓": "⇞/⇟",
    })

    readonly property var titles: ({
        "": Translation.tr("Other shortcuts"),
        "App": Translation.tr("Apps"),
        "Media": Translation.tr("Media"),
        "Screen": Translation.tr("Screen"),
        "Session": Translation.tr("Session"),
        "Shell": Translation.tr("Shell"),
        "Utilities": Translation.tr("Utilities"),
        "Window": Translation.tr("Windows"),
        "Workspace": Translation.tr("Workspaces")
    })

    property var keyBlacklist: ["SUPER_L", "SUPER_R"]
    property var keySubstitutions: Object.assign({
        "Super": "",
        "mouse_up": "Scroll ↓",    // ikr, weird
        "mouse_down": "Scroll ↑",  // trust me bro
        "mouse:272": Translation.tr("Left click"),
        "mouse:273": Translation.tr("Right click"),
        "mouse:275": "MouseBack",
        "Slash": "/",
        "Hash": "#",
        "Return": Translation.tr("Enter"),
        "Period": ".",
        "Minus": "-",
        "Equal": /^(es|latam|pt|it|de|ch|at|no|se|fi|dk|is)/.test(HyprlandXkb.currentLayoutCode) ? "+" : "=", // There, = needs Shift and + has its key
        "Space": Translation.tr("Space"),
        "Print": Translation.tr("Print Screen"),
        "Delete": Translation.tr("Delete key"),
        "Escape": Translation.tr("Esc"),
        "Page_Up": Translation.tr("Page Up"),
        "Page_Down": Translation.tr("Page Down"),
        // "Shift": "",
      },
      !!Config.options.cheatsheet.superKey ? {
          "Super": Config.options.cheatsheet.superKey,
      }: {},
      Config.options.cheatsheet.useMacSymbol ? macSymbolMap : {},
      Config.options.cheatsheet.useFnSymbol ? functionSymbolMap : {},
      Config.options.cheatsheet.useMouseSymbol ? mouseSymbolMap : {},
    )

    function modMaskToStringList(modMask: int): list<string> {
        var list = [];
        // Funny mathematical order but we wanna have this natural user-facing order
        if (modMask & (1 << 2)) { list.push("Ctrl"); }
        if (modMask & (1 << 6)) { list.push("Super"); }
        if (modMask & (1 << 0)) { list.push("Shift"); }
        if (modMask & (1 << 3)) { list.push("Alt"); }
        if (modMask & (1 << 1)) { list.push("Caps"); }
        if (modMask & (1 << 4)) { list.push("Mod2"); }
        if (modMask & (1 << 5)) { list.push("Mod3"); }
        if (modMask & (1 << 7)) { list.push("Mod5"); }
        return list;
    }

    visible: repeater.model.length > 0
    spacing: titleSpacing

    StyledText {
        anchors.left: parent.left
        text: root.titles[root.categoryName] ?? root.categoryName
        font.pixelSize: Math.round(Appearance.font.pixelSize.title * root.fit)
    }

    function hasDescription(bind) {
        return bind.description?.length > 0;
    }

    function isCategory(bind, categoryName) {
        return bind.description.substring(0, bind.description.indexOf(":")) === categoryName;
    }

    function isUncategorized(bind) {
        return bind.description.indexOf(":") === -1;
    }

    function containsNonFirstRepetitive(bind) {
        const key = bind.key;
        if (key.includes("mouse") || key.includes("page")) return false;
        // Contains non-1 number
        if (/\d/.test(key) && !key.includes("1") && !/^F\d/.test(key)) return true;
        // Contains non-left direction
        if (/^(right|up|down)\b/i.test(key)) return true;
        return false;
    }

    function containsFirstRepetitive(bind) {
        const key = bind.key;
        return key.includes("1") || /left/i.test(key);
    }

    function transformKey(key) {
        const replaced = root.keySubstitutions[key] || key;
        const denumbered = replaced === "1" ? "1 … 0" : replaced;
        const dedirectioned = denumbered.replace(/^Left$/, root.categoryName === "Workspace" ? "← →" : "← ↑ ↓ →");
        return dedirectioned;
    }

    function transformDescription(bind, categoryName) {
        const description = bind.description
        const regex = new RegExp("\\s*" + categoryName + "\\s*:\\s*");
        const decategorized = description.replace(regex, "");
        if (!containsFirstRepetitive(bind)) return decategorized;
        const denumbered = decategorized.replace("1", "<Number>");
        const dedirectioned = denumbered.replace(/ \b(left|right|up|down)\b/i, " <Direction>");
        return dedirectioned;
    }

    Column {
        anchors.left: parent.left // A column does not mirror by itself those of different widths
        spacing: 4
        Repeater {
            id: repeater
            model: {
                if (!root.isCategorized) {
                    return HyprlandKeybinds.keybinds.filter(bind => root.hasDescription(bind) && root.isUncategorized(bind) && !root.containsNonFirstRepetitive(bind));
                }
                return HyprlandKeybinds.keybinds.filter(bind => root.hasDescription(bind) && root.isCategory(bind, root.categoryName) && !root.containsNonFirstRepetitive(bind));
            }
            delegate: BindLine {
                required property var modelData
                keyData: modelData
                categoryName: root.categoryName
            }
        }
    }

    component BindLine: Row {
        anchors.left: parent?.left
        id: bindLine
        required property var keyData
        property string categoryName: ""

        Row {
            spacing: 16 * root.fit
            Item {
                id: keys
                width: root.maxBindWidth
                height: modRow.height
                Row {
                    id: modRow
                    LayoutMirroring.enabled: false // Ctrl + C, as they are pressed
                    LayoutMirroring.childrenInherit: true
                    Component.onCompleted: root.maxBindWidth = Math.max(root.maxBindWidth, implicitWidth)
                    x: Translation.rightToLeft ? keys.width - width : 0
                    spacing: 4
                    Repeater {
                        model: {
                            const modList = root.modMaskToStringList(bindLine.keyData.modmask).map(mod => root.keySubstitutions[mod] || mod)
                            if (modList.length == 0) return []
                            if (Config.options.cheatsheet.splitButtons) return modList;
                            return [modList.join(" ")]
                        }
                        delegate: KeyboardKey {
                            required property var modelData
                            key: root.transformKey(modelData)
                            pixelSize: Math.round(Config.options.cheatsheet.fontSize.key * root.fit)
                        }
                    }
                    StyledText {
                        id: keybindPlus
                        anchors.verticalCenter: parent.verticalCenter
                        visible: !keyBlacklist.includes(bindLine.keyData.key) && bindLine.keyData.modmask > 0
                        text: "+"
                    }
                    KeyboardKey {
                        id: keybindKey
                        anchors.verticalCenter: parent.verticalCenter
                        visible: !keyBlacklist.includes(bindLine.keyData.key)
                        key: root.transformKey(bindLine.keyData.key)
                        pixelSize: Math.round(Config.options.cheatsheet.fontSize.key * root.fit)
                        color: Appearance.colors.colOnLayer0
                    }
                }
            }
            Item {
                anchors.verticalCenter: parent.verticalCenter
                implicitWidth: commentText.implicitWidth + root.columnSpacing
                implicitHeight: commentText.implicitHeight
                StyledText {
                    id: commentText
                    anchors.verticalCenter: parent.verticalCenter
                    anchors.left: parent.left
                    font.pixelSize: Math.round((Config.options.cheatsheet.fontSize.comment || Appearance.font.pixelSize.smaller) * root.fit)
                    text: Translation.tr(root.transformDescription(bindLine.keyData, bindLine.categoryName).trim())
                }
            }
        }
    }
}