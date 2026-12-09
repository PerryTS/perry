const seen = [];
const other = {
  get size() { seen.push('size'); return 3 },
  get has() { seen.push('has'); return function (v) { seen.push('has ' + v); return v === 2 } },
  get keys() { seen.push('keys'); return function () { seen.push('iterate'); return [2, 3, 4].values() } }
};
const result = new Set([1, 2]).difference(other);
console.log('result', result.has(1), result.has(2));
console.log('observed', seen.join(','));
