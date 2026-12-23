// typeof sees the CommonJS bindings __dirname and __filename, and neither in an ES module.
import entry from "./fixtures/path-bindings/entry.cjs";
import strict from "./fixtures/path-bindings/strict.cjs";
import { kinds } from "./fixtures/path-bindings/module.mjs";
console.log(JSON.stringify(entry));
console.log(strict.kinds, kinds);
console.log(typeof __dirname, typeof (globalThis as any).__filename);
