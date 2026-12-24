// R-CJS-FLAT: a module-scope const read through an exported function during a
// require cycle, before its declaration ran, throws ReferenceError as in the
// factory; later it reads the value.
const a = require('./fixtures/cjs_flat/tdz_a.cjs');
console.log(a.fromB);
console.log(a.again());
