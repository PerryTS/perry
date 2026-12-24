// R-CJS-FLAT: a require cycle sees the same partial exports in the flat form,
// and a replaced module.exports is what the requirer gets.
const a = require('./fixtures/cjs_flat/cyc_a.cjs');
const b = require('./fixtures/cjs_flat/cyc_b.cjs');
console.log(a.fromB, a.bLater(), new a.A().name(), b.seen, Object.keys(a).join(','));
