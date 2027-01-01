// The loop of an iterator helper collects: see runtime-loops-collect.ts.
const MB = 1 << 20;
const lengths = Array.from({ length: 6144 }, (_, i) => MB + i);
const pad = String.prototype.padEnd.bind("x") as any;
console.log("iterator", (lengths.values() as any).every(pad));
