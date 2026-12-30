// sizes: 2000 20000
// operation: one date written with Intl.DateTimeFormat
const N = Number(process.argv[2] ?? 1);
const f = new Intl.DateTimeFormat("en-US", { dateStyle: "medium", timeStyle: "short", timeZone: "Europe/Madrid" });
let sum = 0;
for (let i = 0; i < N; i++) sum += f.format(1700000000000 + i * 3661000).length;
console.log(sum);
