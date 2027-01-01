// Map forEach over a bound built-in collects: see runtime-loops-collect.ts.
const MB = 1 << 20;
const lengths = Array.from({ length: 6144 }, (_, i) => MB + i);
const pad = String.prototype.padEnd.bind("x") as any;
new Map(lengths.map((n) => [n, n])).forEach(pad);
console.log("Map forEach");
