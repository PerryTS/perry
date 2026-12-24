// A program that imports an npm package and performs a dynamic import must not
// get `globalThis.AsyncLocalStorage`: node has no such global (only Next.js
// assigns one). The auto `perry.compilePackages` default puts every package
// module on the entry path-init list, and the entry used to seed on a non-empty
// list, so this printed "function true" and built the whole realm at startup.
import { mode } from "parity-conditions";

const m = await import("../async_hooks/fixtures/dynamic_import_als_seed_target.ts");
console.log(typeof (globalThis as any).AsyncLocalStorage, "AsyncLocalStorage" in globalThis);
console.log(mode, m.x);
