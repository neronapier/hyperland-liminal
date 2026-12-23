import QtQuick
import QtQuick.Window

/** Tab goes around inside `target`, a dialog, and not to what is behind. */
QtObject {
    id: root
    required property Item target
    property bool active: true

    function inside(item: Item): bool {
        for (let i = item; i; i = i.parent) if (i === root.target) return true;
        return false;
    }

    readonly property Item keyboardAt: root.active ? root.target.Window.activeFocusItem : null
    onKeyboardAtChanged: {
        const reason = root.keyboardAt?.focusReason;
        const back = reason === Qt.BacktabFocusReason;
        if (!root.keyboardAt || inside(root.keyboardAt) || !(back || reason === Qt.TabFocusReason)) return;
        const first = root.target.nextItemInFocusChain(true);
        if (!first || !inside(first)) return root.target.forceActiveFocus();
        let last = first;
        for (let next = first; back && next && inside(next); next = next.nextItemInFocusChain(true)) {
            last = next;
            if (next.nextItemInFocusChain(true) === first) break;
        }
        const to = back ? last : first;
        Qt.callLater(() => to.forceActiveFocus(reason));
    }
}
