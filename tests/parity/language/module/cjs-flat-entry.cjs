// R-CJS-FLAT: the entry module test, `var module` / `var exports` rebinding
// in a body. These read the module record, so the program is open and every
// module keeps its factory. Behaviour is Node's.
const r = require("./fixtures/cjs_flat/rebound.cjs");
const d = require("./fixtures/cjs_flat/entry_dep.cjs");
console.log(JSON.stringify(r), Object.keys(r).join(","));
console.log(d.isMain, require.main === module);
