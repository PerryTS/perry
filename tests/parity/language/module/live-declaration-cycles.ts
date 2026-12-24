// A module's function declarations are instantiated and their bindings
// initialized when the module graph is linked, before any module is evaluated
// (ECMA-262 16.2.1.7.3.1 InitializeEnvironment). So a cycle partner that is
// evaluated first already reads and calls an exported function, also one its
// module assigns later, and reads the assigned value afterwards: through
// `export function` (plain, async, generator), `export { f as g }`, a named
// default, a re-export chain, `export *`, `export * as N` and the namespace.
// A class declaration is initialized when its statement runs (15.7.15): a
// partner that reads it earlier gets a ReferenceError.
import "./fixtures/live_declaration_cycles/fn_a.ts";
import "./fixtures/live_declaration_cycles/chain_a.ts";
import { f as killed, read } from "./fixtures/live_declaration_cycles/kill_a.ts";
import "./fixtures/live_declaration_cycles/cls_a.ts";
import { f as own } from "./fixtures/live_declaration_cycles/self.ts";

console.log("main", typeof killed, read(), own());
