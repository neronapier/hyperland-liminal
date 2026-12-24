pragma Singleton
import Quickshell
import qs.services

Singleton {
    id: root
    /**
     * @param { string } summary 
     * @returns { string }
     */
    function findSuitableMaterialSymbol(summary = "") {
        const defaultType = 'chat';
        if (summary.length === 0) return defaultType;

        const keywordsToTypes = {
            'reboot': 'restart_alt',
            'record': 'screen_record',
            'battery': 'power',
            'power': 'power',
            'screenshot': 'screenshot_monitor',
            'welcome': 'waving_hand',
            'time': 'scheduleb',
            'installed': 'download',
            'configuration reloaded': 'reset_wrench',
            'unable': 'question_mark',
            "couldn't": 'question_mark',
            'config': 'reset_wrench',
            'update': 'update',
            'ai response': 'neurology',
            'control': 'settings',
            'upsca': 'compare',
            'music': 'queue_music',
            'install': 'deployed_code_update',
            'input': 'keyboard_alt',
            'preedit': 'keyboard_alt',
            'startswith:file': 'folder_copy', // Declarative startsWith check
        };

        const lowerSummary = summary.toLowerCase();

        for (const [keyword, type] of Object.entries(keywordsToTypes)) {
            if (keyword.startsWith('startswith:')) {
                const startsWithKeyword = keyword.replace('startswith:', '');
                if (lowerSummary.startsWith(startsWithKeyword)) {
                    return type;
                }
            } else if (lowerSummary.includes(keyword)) {
                return type;
            }
        }

        return defaultType;
    }

    /**
     * @param { number | string | Date } timestamp 
     * @returns { string }
     */
    function getFriendlyNotifTimeString(timestamp) {
        if (!timestamp) return '';
        const messageTime = new Date(timestamp);
        const now = new Date();
        const diffMs = now.getTime() - messageTime.getTime();

        // Less than 1 minute
        if (diffMs < 60000)
            return Translation.tr("Now");

        // Same day - show relative time
        if (messageTime.toDateString() === now.toDateString()) {
            const diffMinutes = Math.floor(diffMs / 60000);
            const diffHours = Math.floor(diffMs / 3600000);

            if (diffHours > 0) {
                return `${diffHours}h`;
            } else {
                return `${diffMinutes}m`;
            }
        }

        // Yesterday
        if (messageTime.toDateString() === new Date(now.getTime() - 86400000).toDateString())
            return Translation.tr("Yesterday");

        // Older dates
        return Translation.locale.toString(messageTime, "d MMM");
    }

    /**
     * Any program, and any web page through the browser, can send a notification. Only the markup of the
     * specification is left, without images from the network: loading them tells when and where they are read.
     */
    function safeMarkup(body) {
        const attribute = (attributes, name) => {
            const m = attributes.match(new RegExp(`(?:^|\\s)${name}\\s*=\\s*(?:"([^"]*)"|'([^']*)'|([^\\s"']+))`, "i"));
            return (m?.[1] ?? m?.[2] ?? m?.[3] ?? "").replace(/"/g, "&quot;");
        };
        return String(body).replace(/<(?:(\/?)([a-z]+)((?:\s|\/)[^<>]*)?>)?/gi, (all, close, name, attributes) => {
            if (!name) return "&lt;";
            const tag = name.toLowerCase();
            if (["b", "i", "u", "s", "tt", "code", "em", "strong", "p", "br"].includes(tag)) return `<${close}${tag}>`;
            if (tag === "a") {
                const link = attribute(attributes ?? "", "href");
                return close ? "</a>" : /^(https?|mailto):/i.test(link) ? `<a href="${link}">` : "<a>";
            }
            const image = tag === "img" && !close ? attribute(attributes ?? "", "src") : "";
            return /^(file:\/\/)?\/(?!\/)/i.test(image) ? `<img src="${image}">` : "";
        });
    }

    function processNotificationBody(body, appName) {
        let processedBody = body
        
        // Clean Chromium-based browsers notifications - remove first line
        if (appName) {
            const lowerApp = appName.toLowerCase()
            const chromiumBrowsers = [
                "brave", "chrome", "chromium", "vivaldi", "opera", "microsoft edge"
            ]

            if (chromiumBrowsers.some(name => lowerApp.includes(name))) {
                const lines = body.split('\n\n')

                if (lines.length > 1 && lines[0].startsWith('<a')) {
                    processedBody = lines.slice(1).join('\n\n')
                }
            }
        }

        processedBody = root.safeMarkup(processedBody).replace(/<img/gi, '\n\n<img');
        
        return processedBody
    }
}
