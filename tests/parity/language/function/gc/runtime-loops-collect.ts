// Loops the runtime runs itself, without compiled code in them, still collect:
// interpreted code makes 6 GB of strings, a sort calls a built-in
// comparator that makes as much.
const MB = 1 << 20;
const body = ["let total = 0;", "for (let i = 0; i < n; i++)", "total += ('x'.repeat(size) + i).length;", "return total;"];
console.log(new Function("n", "size", body.join(" "))(6144, MB) / MB);

// Each call pads "x" to a megabyte; no result is a number, so nothing moves.
const lengths = Array.from({ length: 6144 }, (_, i) => MB + i);
const order = String.prototype.padEnd.bind("x") as unknown as (a: number, b: number) => number;
lengths.sort(order);
console.log(lengths.length, lengths[0], lengths[6143]);
