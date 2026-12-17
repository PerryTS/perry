// R-CJS-FLAT: module-scope names of a flat body (reassigned extends parent,
// annex B block functions, top-level var, a global-named function) and a
// JSON require in a closed program. Behaviour is Node's.
const s = require("./fixtures/cjs_flat/shapes.cjs");
const data = require("./fixtures/cjs_flat/data.json");
console.log(new s.K().kind(), new s.P().who(), s.K.name, s.P.name);
console.log(s.report(), s.report());
console.log(typeof Promise.resolve, typeof shapesTop, Object.keys(s).join(","));
console.log(data.name, data.n.length);
