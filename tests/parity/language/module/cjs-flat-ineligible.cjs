// R-CJS-FLAT: modules whose body means something else at module scope (a
// top-level this / arguments, a body binding the wrapper's module scope also
// binds) stay factories in a closed program; behaviour is Node's.
const t = require('./fixtures/cjs_flat/inel_this.cjs');
const c = require('./fixtures/cjs_flat/inel_cjs.cjs');
const g = require('./fixtures/cjs_flat/inel_args.cjs');
console.log(t.t, c.v, g.n);
