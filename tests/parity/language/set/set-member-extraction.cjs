const set = new Set([1, 2]);
function extract(s) { return s.difference; }
const f = extract(set);
console.log('extracted', typeof f, f === Reflect.get(set, 'difference'), f === Set.prototype.difference);
if (typeof f === 'function') {
  try { console.log('call', f.call(set, new Set([2])).has(2)); }
  catch (e) { console.log('throw', e.name); }
}
