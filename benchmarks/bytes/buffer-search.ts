// sizes: 50 400
// operation: one line found in a Buffer and copied as text, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const b = Buffer.from(Array.from({ length: 1000 }, (_, i) => "line number " + i + " of the text\n").join(""));
let sum = 0;
for (let r = 0; r < N; r++) for (let at = 0, end; (end = b.indexOf(10, at)) >= 0; at = end + 1) sum += b.toString("utf8", at, end).length;
console.log(sum);
