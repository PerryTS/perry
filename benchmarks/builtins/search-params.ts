// sizes: 5000 50000
// operation: one query of 4 values parsed, changed and written
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let i = 0; i < N; i++) { const p = new URLSearchParams(`page=${i}&size=10&q=hello%20world&tag=a`); p.set("size", "20"); p.append("tag", "b"); sum += p.get("q")!.length + p.toString().length; }
console.log(sum);
