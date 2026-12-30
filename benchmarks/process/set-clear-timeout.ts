// sizes: 50 600
// operation: one setTimeout set and cleared, 1000 per unit
const N = Number(process.argv[2] ?? 1);
let left = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) { const t = setTimeout(() => { left++; }, 30000); clearTimeout(t); }
setTimeout(() => console.log(left), 1);
