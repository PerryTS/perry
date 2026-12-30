// Loops the runtime runs itself, without compiled code in them, still collect:
// interpreted code makes 6 GB of strings, a sort calls a built-in comparator
// that makes as much, and so do the other loops over a built-in callback.
const MB = 1 << 20;
const body = ["let total = 0;", "for (let i = 0; i < n; i++)", "total += ('x'.repeat(size) + i).length;", "return total;"];
console.log(new Function("n", "size", body.join(" "))(6144, MB) / MB);

// Each call pads "x" to a megabyte; no result is a number, so nothing moves.
const lengths = Array.from({ length: 6144 }, (_, i) => MB + i);
const pad = String.prototype.padEnd.bind("x") as any;
lengths.sort(pad);
console.log(lengths.length, lengths[0], lengths[6143]);

// A bound function, then a native body the loop could enter directly.
lengths.forEach(pad);
console.log("forEach");
const long = "x".repeat(MB);
console.log("every", Array.from({ length: 4608 }, () => long).every(btoa as any));
new Map(lengths.map((n) => [n, n])).forEach(pad);
console.log("Map forEach");
console.log("iterator", (lengths.values() as any).every(pad));
