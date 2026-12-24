pragma Singleton

import qs
import qs.modules.common
import qs.modules.common.models
import qs.modules.common.functions
import qs.modules.settings
import QtQuick
import Qt.labs.folderlistmodel
import Quickshell
import Quickshell.Io
import Quickshell.Hyprland

Singleton {
    id: root

    property string query: ""
    onQueryChanged: {
        root.foundFiles = [];
        root.isProgram = false;
        programTimer.restart();
        nonAppResultsTimer.restart();
    }

    function ensurePrefix(prefix) {
        if ([Config.options.search.prefix.action, Config.options.search.prefix.app, Config.options.search.prefix.clipboard, Config.options.search.prefix.emojis, Config.options.search.prefix.math, Config.options.search.prefix.shellCommand, Config.options.search.prefix.webSearch,].some(i => root.query.startsWith(i))) {
            root.query = prefix + root.query.slice(1);
        } else {
            root.query = prefix + root.query;
        }
    }

    // https://specifications.freedesktop.org/menu/latest/category-registry.html
    property list<string> mainRegisteredCategories: ["AudioVideo", "Development", "Education", "Game", "Graphics", "Network", "Office", "Science", "Settings", "System", "Utility"]
    property list<string> appCategories: DesktopEntries.applications.values.reduce((acc, entry) => {
        for (const category of entry.categories) {
            if (!acc.includes(category) && mainRegisteredCategories.includes(category)) {
                acc.push(category);
            }
        }
        return acc;
    }, []).sort()

    // Load user action scripts from ~/.config/illogical-impulse/actions/
    // Uses FolderListModel to auto-reload when scripts are added/removed
    property var userActionScripts: {
        const actions = [];
        for (let i = 0; i < userActionsFolder.count; i++) {
            const fileName = userActionsFolder.get(i, "fileName");
            const filePath = userActionsFolder.get(i, "filePath");
            if (fileName && filePath) {
                const actionName = fileName.replace(/\.[^/.]+$/, ""); // strip extension
                actions.push({
                    action: actionName,
                    execute: ((path) => (args) => {
                        Quickshell.execDetached([path, ...(args ? args.split(" ") : [])]);
                    })(FileUtils.trimFileProtocol(filePath.toString()))
                });
            }
        }
        return actions;
    }

    FolderListModel {
        id: userActionsFolder
        folder: Qt.resolvedUrl(Directories.userActions)
        showDirs: false
        showHidden: false
        sortField: FolderListModel.Name
    }

    property var searchActions: [
        {
            action: "accentcolor",
            execute: args => {
                Quickshell.execDetached(["liminal", "wallpaper", "--noswitch", "--color", ...(args != '' ? [`${args}`] : [])]);
            }
        },
        {
            action: "dark",
            execute: () => {
                Quickshell.execDetached(["liminal", "wallpaper", "--mode", "dark", "--noswitch"]);
            }
        },
        {
            action: "konachanwallpaper",
            execute: () => {
                Quickshell.execDetached(["liminal", "wallpaper", "random", "konachan"]);
            }
        },
        {
            action: "light",
            execute: () => {
                Quickshell.execDetached(["liminal", "wallpaper", "--mode", "light", "--noswitch"]);
            }
        },
        {
            action: "superpaste",
            execute: args => {
                if (!/^(\d+)/.test(args.trim())) {
                    // Invalid if doesn't start with numbers
                    Quickshell.execDetached(["notify-send", Translation.tr("Superpaste"), Translation.tr("Usage: <tt>%1superpaste NUM_OF_ENTRIES[i]</tt>\nSupply <tt>i</tt> when you want images\nExamples:\n<tt>%1superpaste 4i</tt> for the last 4 images\n<tt>%1superpaste 7</tt> for the last 7 entries").arg(Config.options.search.prefix.action), "-a", "Umbra"]);
                    return;
                }
                const syntaxMatch = /^(?:(\d+)(i)?)/.exec(args.trim());
                const count = syntaxMatch[1] ? parseInt(syntaxMatch[1]) : 1;
                const isImage = !!syntaxMatch[2];
                Cliphist.superpaste(count, isImage);
            }
        },
        {
            action: "todo",
            execute: args => {
                Todo.addTask(args);
            }
        },
        {
            action: "wallpaper",
            execute: () => {
                Hyprland.dispatch(`hl.dsp.global("quickshell:wallpaperSelectorToggle")`)
            }
        },
        {
            action: "wipeclipboard",
            execute: () => {
                Cliphist.wipe();
            }
        },
    ]

    // Combined built-in and user actions
    property var allActions: searchActions.concat(userActionScripts)

    property string mathResult: ""
    property var foundFiles: []
    property bool isProgram: false // The first word is a program that exists
    readonly property var fileSymbols: ({ folder: "folder", image: "image", video: "movie", audio: "music_note", pdf: "picture_as_pdf", archive: "folder_zip", doc: "description", sheet: "table_chart", slides: "slideshow", book: "menu_book", text: "notes", code: "code" })
    property bool clipboardWorkSafetyActive: {
        const enabled = Config.options.workSafety.enable.clipboard;
        const sensitiveNetwork = (StringUtils.stringListContainsSubstring(Network.networkName.toLowerCase(), Config.options.workSafety.triggerCondition.networkNameKeywords));
        return enabled && sensitiveNetwork;
    }

    function containsUnsafeLink(entry) {
        if (entry == undefined)
            return false;
        const unsafeKeywords = Config.options.workSafety.triggerCondition.linkKeywords;
        return StringUtils.stringListContainsSubstring(entry.toLowerCase(), unsafeKeywords);
    }

    Timer {
        id: nonAppResultsTimer
        interval: Config.options.search.nonAppResultDelay
        onTriggered: {
            let expr = root.query;
            if (expr.startsWith(Config.options.search.prefix.math)) {
                expr = expr.slice(Config.options.search.prefix.math.length);
            }
            root.searchFiles();
            root.mathResult = "";
            // Without a number it is a word, and qalc makes units and constants of its letters
            if (/\d/.test(expr))
                mathProc.calculateExpression(expr);
        }
    }

    Timer {
        id: programTimer
        interval: 150
        onTriggered: {
            const q = root.query.trim();
            if (q.length < 3 || !root.isPlain(q)) return;
            programProc.running = false;
            programProc.command = ["liminal", "apps", "exists", "--", q.split(/\s/)[0]];
            programProc.running = true;
        }
    }

    /** The ones that start with a symbol ask for something else. */
    function isPlain(q) {
        return /^[\w\u0080-\uffff]/.test(q);
    }

    /** The names are read on starting to write, and forgotten by the program itself when nobody searches any more. */
    function searchFiles() {
        const q = root.query.trim();
        if (!Config.options.search.files || q.length < 2 || !root.isPlain(q)) return;
        if (filesProc.running) filesProc.write(JSON.stringify({ q: q, max: 6 }) + "\n");
        else filesProc.running = true;
    }

    Process {
        id: programProc
        onExited: code => root.isProgram = code === 0
    }

    Process {
        id: filesProc
        command: ["liminal", "files", "find"]
        stdinEnabled: true
        onStarted: root.searchFiles()
        stdout: SplitParser {
            onRead: line => {
                const r = JSON.parse(line);
                if (r.q === root.query.trim()) root.foundFiles = r.files;
            }
        }
    }

    Process {
        id: mathProc
        property list<string> baseCommand: ["liminal", "calc", "--"]
        function calculateExpression(expression) {
            mathProc.running = false;
            mathProc.command = baseCommand.concat(expression);
            mathProc.running = true;
        }
        stdout: SplitParser {
            onRead: data => {
                root.mathResult = data.replace(/\./g, Qt.locale().decimalPoint);
            }
        }
    }

    property list<var> results: {
        // Search results are handled here
        ////////////////// Skip? //////////////////
        if (root.query == "")
            return [];

        ///////////// Special cases ///////////////
        if (root.query.startsWith(Config.options.search.prefix.clipboard)) {
            // Clipboard
            const searchString = StringUtils.cleanPrefix(root.query, Config.options.search.prefix.clipboard);
            return Cliphist.fuzzyQuery(searchString).map((entry, index, array) => {
                const mightBlurImage = Cliphist.entryIsImage(entry) && root.clipboardWorkSafetyActive;
                let shouldBlurImage = mightBlurImage;
                if (mightBlurImage) {
                    shouldBlurImage = shouldBlurImage && (root.containsUnsafeLink(array[index - 1]) || root.containsUnsafeLink(array[index + 1]));
                }
                const imageSize = Cliphist.entryIsImage(entry) ? entry.match(/(\d+)x(\d+)[^x]*$/) : null;
                const type = `#${entry.match(/^\s*(\S+)/)?.[1] || ""}`;
                return resultComp.createObject(null, {
                    rawValue: entry,
                    name: imageSize ? `${Translation.tr("Image")} · ${imageSize[1]} × ${imageSize[2]}` : StringUtils.cleanCliphistEntry(entry),
                    verb: "",
                    type: type,
                    execute: () => {
                        Cliphist.copy(entry);
                    },
                    actions: [resultComp.createObject(null, {
                            name: Translation.tr("Copy"),
                            iconName: "content_copy",
                            iconType: LauncherSearchResult.IconType.Material,
                            execute: () => {
                                Cliphist.copy(entry);
                            }
                        }), resultComp.createObject(null, {
                            name: Translation.tr("Delete"),
                            iconName: "delete",
                            iconType: LauncherSearchResult.IconType.Material,
                            execute: () => {
                                Cliphist.deleteEntry(entry);
                            }
                        })],
                    blurImage: shouldBlurImage
                });
            }).filter(Boolean);
        } else if (root.query.startsWith(Config.options.search.prefix.emojis)) {
            // Clipboard
            const searchString = StringUtils.cleanPrefix(root.query, Config.options.search.prefix.emojis);
            return Emojis.fuzzyQuery(searchString).map(entry => {
                const emoji = entry.match(/^\s*(\S+)/)?.[1] || "";
                return resultComp.createObject(null, {
                    rawValue: entry,
                    name: entry.replace(/^\s*\S+\s+/, ""),
                    iconName: emoji,
                    iconType: LauncherSearchResult.IconType.Text,
                    verb: Translation.tr("Copy"),
                    type: Translation.tr("Emoji"),
                    execute: () => {
                        Quickshell.clipboardText = entry.match(/^\s*(\S+)/)?.[1];
                    }
                });
            }).filter(Boolean);
        }

        ////////////////// Init ///////////////////
        const mathResultObject = resultComp.createObject(null, {
            name: root.mathResult,
            verb: Translation.tr("Copy"),
            type: Translation.tr("Math result"),
            fontType: LauncherSearchResult.FontType.Monospace,
            iconName: 'calculate',
            iconType: LauncherSearchResult.IconType.Material,
            execute: () => {
                Quickshell.clipboardText = root.mathResult;
            }
        });
        const appResultObjects = AppSearch.fuzzyQuery(StringUtils.cleanPrefix(root.query, Config.options.search.prefix.app)).map(entry => {
            return resultComp.createObject(null, {
                type: Translation.tr("App"),
                id: entry.id,
                name: entry.name,
                iconName: entry.icon,
                iconType: LauncherSearchResult.IconType.System,
                verb: Translation.tr("Open"),
                execute: () => {
                    if (!entry.runInTerminal)
                        entry.execute();
                    else
                        UserOrder.run(Config.options.apps.terminal, ["-e", ...entry.command]);
                },
                comment: entry.comment,
                runInTerminal: entry.runInTerminal,
                genericName: entry.genericName,
                keywords: entry.keywords,
                actions: (NvidiaCard.available && !NvidiaCard.always(entry.id) ? [resultComp.createObject(null, {
                    name: Translation.tr("Open with the NVIDIA card"),
                    iconName: "memory",
                    iconType: LauncherSearchResult.IconType.Material,
                    execute: () => {
                        GlobalStates.overviewOpen = false;
                        GlobalStates.searchOpen = false;
                        NvidiaCard.open(entry.id);
                    }
                })] : []).concat(entry.actions.map(action => {
                    return resultComp.createObject(null, {
                        name: action.name,
                        iconName: action.icon,
                        iconType: LauncherSearchResult.IconType.System,
                        execute: () => {
                            if (!action.runInTerminal)
                                action.execute();
                            else
                                UserOrder.run(Config.options.apps.terminal, ["-e", ...action.command]);
                        }
                    });
                }))
            });
        });
        const commandResultObject = resultComp.createObject(null, {
            name: StringUtils.cleanPrefix(root.query, Config.options.search.prefix.shellCommand).replace("file://", ""),
            verb: Translation.tr("Run"),
            type: Translation.tr("Command"),
            fontType: LauncherSearchResult.FontType.Monospace,
            iconName: 'terminal',
            iconType: LauncherSearchResult.IconType.Material,
            execute: () => {
                let cleanedCommand = root.query.replace("file://", "");
                cleanedCommand = StringUtils.cleanPrefix(cleanedCommand, Config.options.search.prefix.shellCommand);
                if (cleanedCommand.startsWith(Config.options.search.prefix.shellCommand)) {
                    cleanedCommand = cleanedCommand.slice(Config.options.search.prefix.shellCommand.length);
                }
                // It needs a terminal to ask for the password
                if (cleanedCommand.startsWith("sudo"))
                    UserOrder.inTerminal(cleanedCommand);
                else
                    UserOrder.run(cleanedCommand);
            }
        });
        const webSearchResultObject = resultComp.createObject(null, {
            name: StringUtils.cleanPrefix(root.query, Config.options.search.prefix.webSearch),
            verb: Translation.tr("Search"),
            type: Translation.tr("Web search"),
            iconName: 'travel_explore',
            iconType: LauncherSearchResult.IconType.Material,
            execute: () => {
                let query = StringUtils.cleanPrefix(root.query, Config.options.search.prefix.webSearch);
                let url = Config.options.search.engineBaseUrl + encodeURIComponent(query);
                for (let site of Config.options.search.excludedSites) {
                    url += ` -site:${site}`;
                }
                Qt.openUrlExternally(url);
            }
        });
        const launcherActionObjects = root.allActions.filter(a => a.action !== "konachanwallpaper" || Config.options.policies.weeb === 1).map(action => {
            const actionString = `${Config.options.search.prefix.action}${action.action}`;
            if (actionString.startsWith(root.query) || root.query.startsWith(actionString)) {
                return resultComp.createObject(null, {
                    name: root.query.startsWith(actionString) ? root.query : actionString,
                    verb: Translation.tr("Run"),
                    type: Translation.tr("Action"),
                    iconName: 'settings_suggest',
                    iconType: LauncherSearchResult.IconType.Material,
                    execute: () => {
                        action.execute(root.query.split(" ").slice(1).join(" "));
                    }
                });
            }
            return null;
        }).filter(Boolean);

        //////// Prioritized by prefix /////////
        let result = [];
        const startsWithNumber = /^\d/.test(root.query);
        const startsWithMathPrefix = root.query.startsWith(Config.options.search.prefix.math);
        const startsWithShellCommandPrefix = root.query.startsWith(Config.options.search.prefix.shellCommand);
        const startsWithWebSearchPrefix = root.query.startsWith(Config.options.search.prefix.webSearch);
        const hasMathResult = root.mathResult !== "" && /\d/.test(root.query);
        if ((startsWithNumber || startsWithMathPrefix) && hasMathResult) {
            result.push(mathResultObject);
        } else if (startsWithShellCommandPrefix) {
            result.push(commandResultObject);
        } else if (startsWithWebSearchPrefix) {
            result.push(webSearchResultObject);
        }

        //////////////// Apps //////////////////
        result = result.concat(appResultObjects);

        /////////////// Settings ///////////////
        if (/^[a-z\u00c0-\uffff]/i.test(root.query) && root.query.trim().length > 2)
            result = result.concat(SettingsIndex.search(root.query).slice(0, 4).map(hit => resultComp.createObject(null, {
                type: [Translation.tr("Settings"), hit.detail].filter(Boolean).join(" · "),
                name: hit.name,
                iconName: hit.icon,
                iconType: LauncherSearchResult.IconType.Material,
                verb: Translation.tr("Open"),
                execute: () => Quickshell.execDetached(["liminal", "settings", [hit.page, hit.section].filter(Boolean).join("/")])
            })));

        //////////////// Files /////////////////
        result = result.concat(root.foundFiles.map(file => resultComp.createObject(null, {
            type: [file.d ? Translation.tr("Folder") : Translation.tr("File"), file.p].filter(Boolean).join(" · "),
            rawValue: file.u,
            name: file.n,
            iconName: root.fileSymbols[file.k] ?? "draft",
            iconType: LauncherSearchResult.IconType.Material,
            verb: Translation.tr("Open"),
            execute: () => Quickshell.execDetached(["xdg-open", file.u]), // Through Qt, the portal would ask with which program
            actions: [resultComp.createObject(null, {
                name: Translation.tr("Show in folder"),
                iconName: "folder_open",
                iconType: LauncherSearchResult.IconType.Material,
                execute: () => {
                    GlobalStates.overviewOpen = false;
                    Quickshell.execDetached(["liminal", "files", "open", "--select", "--", file.u]);
                }
            })]
        })));

        ////////// Launcher actions ////////////
        result = result.concat(launcherActionObjects);

        /// Math result, command, web search ///
        if (Config.options.search.prefix.showDefaultActionsWithoutPrefix) {
            if (!startsWithShellCommandPrefix && root.isProgram)
                result.push(commandResultObject);
            if (!startsWithNumber && !startsWithMathPrefix && hasMathResult)
                result.push(mathResultObject);
            if (!startsWithWebSearchPrefix)
                result.push(webSearchResultObject);
        }

        return result;
    }

    Component {
        id: resultComp
        LauncherSearchResult {}
    }
}
