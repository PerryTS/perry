Whole-program facts: an export of a module the realm declares by name alone
(`better-sqlite3`, `node:sqlite`, `ws`, `node-pty`, `bun`, ...) is an unknown
value, not `undefined`. Such a declaration has neither an own key nor a
prototype, because the runtime adds the module's exports by name, so it says
nothing about a key it does not list. Before, `new Database(":memory:")` had no
value in the facts, `if (!db)` was taken as always true, and a database kept in
a variable was opened again on every call.
