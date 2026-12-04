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
const s = new Set([1, 2]);
const arg = new Set([2]);
Set.prototype.difference = function (other) { return this === s && other === arg; };
console.log('replacement', s.difference(arg));
Object.defineProperty(s, 'difference', {get() { return function () { return 7; }; }});
console.log('own', s.difference(arg), 'extracted', [...saved.call(s, arg)].join(','));
Set.prototype.difference = saved;
