// sizes: 2000 20000
// operation: one price written with Intl.NumberFormat
const N = Number(process.argv[2] ?? 1);
const f = new Intl.NumberFormat("en-US", { style: "currency", currency: "USD" });
let sum = 0;
for (let i = 0; i < N; i++) sum += f.format(i * 12.34).length;
console.log(sum);
