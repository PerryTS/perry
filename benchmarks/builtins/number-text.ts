// sizes: 500 4000
// operation: one number written with toFixed and read with parseFloat, 1000 per unit
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) sum += parseFloat((i * 1.37 + r).toFixed(2));
console.log(sum.toFixed(2));
