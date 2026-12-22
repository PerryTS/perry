// `a - b` over data with NaN answers NaN (read as equal) for every pair with a
// NaN, so the result depends on the order of the comparator calls. Node's
// short-array order is the reference.
console.log([NaN, 3, 1, NaN, 2].sort((a, b) => a - b).join(','));
console.log([NaN, 3, 1, NaN, 2].toSorted((a, b) => a - b).join(','));
console.log(new Float64Array([NaN, 3, 1, NaN, 2]).sort((a, b) => a - b).join(','));
