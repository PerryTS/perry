// A CommonJS module's `exports` is a plain object: a test of its
// [[Prototype]] keeps it, unfinished in a require cycle or complete.
// (`a.cjs` marks its own with `__esModule`: Node gives unmarked unfinished
// exports another prototype.)
const seen = [];
function look(name, x) {
  if (Object.getPrototypeOf(x) === Object.prototype) seen.push(name + ':' + typeof x.first + ',' + typeof x.last);
  else seen.push(name + ':other');
}
module.exports.look = look;
const a = require('./fixtures/plain_object_exports/a.cjs');
look('a', a);
look('class', require('./fixtures/plain_object_exports/klass.cjs'));
look('made from its prototype', Object.create(Object.getPrototypeOf(a)));
const cache = require.cache;
if (Object.getPrototypeOf(cache) === Object.prototype) seen.push('cache:' + typeof cache.first);
else seen.push('cache:other');
// The value past the test, read beside another object with the same keys.
const other = { pad: 'p', last: () => 'other', first: 'o' };
function pick(x) {
  if (Object.getPrototypeOf(x) === Object.prototype) return x;
  return other;
}
for (const x of [a, other, [1]]) {
  const r = pick(x);
  seen.push('picked:' + r.first + ',' + r.last());
}
console.log(seen.join('\n'));
