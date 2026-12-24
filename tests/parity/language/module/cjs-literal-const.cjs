// R-LITCONST (CJSGAP C1): a CommonJS factory's literal `const` is copied to
// module scope so the classes and helpers reading it leave the factory. Every
// observable read must match Node: values, TDZ, const writes, shadowing,
// exports, reloads, cycles, eval in the factory.
const lib = require('./fixtures/cjs_literal_const/lib.cjs');
const v = new lib.Vector();
console.log(v.size, JSON.stringify(v.name), v.nothing, v.missing, v.on, v.cap, lib.Vector.LIMIT);
console.log(v.grow(), v.grow(3), v.label(), v.shadowed(), v.kinds());
console.log(lib.K, lib.NAME === "it's \"q\"\n", typeof lib.NOTHING);

const objExports = require('./fixtures/cjs_literal_const/obj_exports.cjs');
console.log(objExports.K, new objExports.P().read(), Object.keys(objExports).join(','));

const tdz = require('./fixtures/cjs_literal_const/tdz.cjs');
console.log(tdz.helperBefore, tdz.helperAfter);
try {
  console.log(require('./fixtures/cjs_literal_const/tdz_static.cjs').V);
} catch (e) {
  console.log(e.name);
}

const writes = require('./fixtures/cjs_literal_const/writes.cjs');
console.log(writes.constWrite, writes.letValue, writes.identity);

const p = require.resolve('./fixtures/cjs_literal_const/reload.cjs');
const first = require('./fixtures/cjs_literal_const/reload.cjs');
delete require.cache[p];
const second = require('./fixtures/cjs_literal_const/reload.cjs');
console.log(first.read(), second.read(), first.count, second.count);

const a = require('./fixtures/cjs_literal_const/cycle_a.cjs');
console.log(a.fromB, new a.A().m());

const ev = require('./fixtures/cjs_literal_const/eval.cjs');
console.log(ev.read(), ev.viaEval);
