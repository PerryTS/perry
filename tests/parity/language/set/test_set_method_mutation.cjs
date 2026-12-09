function modifying(method) {
  const set = new Set([1, 2, 3]);
  const seen = [];
  const other = { size: 10, has(v) {
    seen.push(v);
    if (v === 1) { set.delete(2); set.add(4); }
    return method === 'isSubsetOf' || (method !== 'isDisjointFrom' && v !== 2);
  }, keys() { throw new Error('unexpected keys'); } };
  const result = set[method](other);
  console.log(method, seen.join(','), typeof result === 'boolean' ? result : [...result].join(','));
}
for (const name of ['difference', 'intersection', 'isSubsetOf', 'isDisjointFrom']) modifying(name);

for (const name of ['union', 'intersection', 'difference', 'symmetricDifference']) {
  const receiver = new Set([1, 2]);
  const other = {size: 0, has() { throw new Error('unexpected has'); }, keys() {
    receiver.delete(1); receiver.add(3);
    return [3, 3, 4].values();
  }};
  console.log(name, [...receiver[name](other)].join(','));
}
const saved = Set.prototype.difference;
class Derived extends Set {}
const s = new Derived([1, 2]);
const arg = new Set([2]);
Derived.prototype.difference = function (other) { return this === s && other === arg; };
console.log('replacement', s.difference(arg));
Object.defineProperty(s, 'difference', {get() { return function () { return 7; }; }});
console.log('own', s.difference(arg), 'extracted', [...saved.call(s, arg)].join(','));
for (const name of ['isSupersetOf', 'isDisjointFrom']) {
  for (const behavior of ['throws', 'primitive', 'absent']) {
    const receiver = new Set([1, 2]);
    const iterator = {
      next() { return { done: false, value: name === 'isSupersetOf' ? 3 : 1 }; },
      get return() {
        console.log('close', name, behavior);
        if (behavior === 'throws') throw new RangeError();
        if (behavior === 'primitive') return () => 1;
      },
    };
    const other = { size: 1, has() {}, keys() { return iterator; } };
    try { console.log(receiver[name](other)); } catch (error) { console.log(error.name); }
  }
}
