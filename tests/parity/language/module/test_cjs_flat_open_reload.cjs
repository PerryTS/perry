// R-CJS-FLAT: a program that deletes a require.cache entry is not closed, so
// no module is flat and the re-require runs the body again.
const c1 = require('./fixtures/cjs_flat/counter.cjs');
console.log(c1.runs(), c1.id);
delete require.cache[require.resolve('./fixtures/cjs_flat/counter.cjs')];
const c2 = require('./fixtures/cjs_flat/counter.cjs');
console.log(c2.runs(), c2.id, c1 === c2);
