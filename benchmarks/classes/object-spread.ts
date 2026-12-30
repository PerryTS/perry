// sizes: 100 500
// operation: one object copied with spread and with rest, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const base = { host: "localhost", port: 80, tls: false, retries: 3 };
let sum = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) { const o = { ...base, port: i, name: "x" }; const { host, ...rest } = o; sum += host.length + rest.port; }
console.log(sum);
