// A CommonJS module requires a package that is installed beside it, in a folder below the entry file's.
import entry from "./fixtures/nested-package/entry.cjs";
import { source, which } from "./fixtures/nested-package/module.mjs";
import one from "./fixtures/nested-package/one/index.cjs";
import two from "./fixtures/nested-package/two/index.cjs";
console.log((entry as any).seen.join(), await (entry as any).imported, which);
// Its `main` counts for `import` and `require`, not the TypeScript source beside it.
console.log((source as any).from, (entry as any).source.from, source === (entry as any).source);
// One copy of a package has a native addon, the other does not.
console.log((one as any).copy, (two as any).copy);
// A CommonJS entry with an ES module source beside it.
console.log((entry as any).side, (entry as any).shapes.join());
console.log((entry as any).lateObject().value, (entry as any).lateObject() === (entry as any).lateObject());
