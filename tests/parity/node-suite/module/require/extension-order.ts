// `require` of a path without an extension tries `.js` and `.json`; a `.cjs` or `.mjs` beside them does not count.
import entry from "./fixtures/extension-order/entry.cjs";
import star from "./fixtures/extension-order/star.cjs";
console.log((entry as any).seen.join(), (entry as any).late(), (star as any).from);
