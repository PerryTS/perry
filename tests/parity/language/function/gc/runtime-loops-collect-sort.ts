// A sort that calls a built-in comparator collects: see runtime-loops-collect.ts.
const MB = 1 << 20;

// Each call pads "x" to a megabyte; no result is a number, so nothing moves.
const lengths = Array.from({ length: 6144 }, (_, i) => MB + i);
const pad = String.prototype.padEnd.bind("x") as any;
lengths.sort(pad);
console.log(lengths.length, lengths[0], lengths[6143]);
