// R-CJS-FLAT: flat modules run where their require runs: an eager require in
// body order, a require inside a function when the function is called.
console.log('1 entry start');
const e = require('./fixtures/cjs_flat/eager.cjs');
console.log('3 after eager', e.bump(), e.bump());
function load() { return require('./fixtures/cjs_flat/lazy.cjs'); }
console.log('4 before lazy');
const l = load();
console.log(l.value, new l.K().k, load() === l);
console.log('5 end');
