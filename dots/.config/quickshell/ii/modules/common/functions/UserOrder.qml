pragma Singleton
import Quickshell
import qs.modules.common

/**
 * The only place of the interface that starts an interpreter, because what it runs is written in its language on purpose
 * by the user: the programs of `Config.options.apps`, what follows «$» in the search, and the orders of the AI that
 * the user has read and approved.
 *
 * Everything else is a list of arguments or an order of `liminal`. `rust/tests/interface.rs` checks both things.
 * What comes from elsewhere (a name, a file) goes in `args`: each one arrives whole, and is never read as code.
 */
Singleton {
    function argv(order: string, args = []): var {
        return ["bash", "-c", args.length > 0 ? `${order} "$@"` : order, "umbra", ...args];
    }

    /** In a terminal, which stays open: it asks for the password, or has something to read. */
    function inTerminal(order: string): void {
        run(Config.options.apps.terminal, ["fish", "-C", order]);
    }

    function run(order: string, args = []): void {
        Quickshell.execDetached(argv(order, args));
    }
}
