// sizes: 5000 40000
// operation: one line of 100 fields split, trimmed and joined
const N = Number(process.argv[2] ?? 1);
const row = Array.from({ length: 100 }, (_, i) => " field" + i).join(",");
let sum = 0;
for (let r = 0; r < N; r++) sum += row.split(",").map((s) => s.trim()).join(";").length;
console.log(sum);
