// Types are erased before Node looks at the syntax, and `import()` is no module
// syntax: this entry is CommonJS, so its ticks run first (#18079).
import type { Stats } from "node:fs";
export type Size = Stats["size"];
export interface Named { name: string }
if (process.argv.length > 99) import("node:fs");
process.nextTick(() => console.log("tick"));
Promise.resolve().then(() => console.log("promise"));
