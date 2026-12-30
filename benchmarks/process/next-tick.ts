// sizes: 300 2500
// operation: one process.nextTick, 1000 per unit
const N = Number(process.argv[2] ?? 1);
let left = N * 1000, sum = 0;
function tick() { sum += left; if (--left > 0) process.nextTick(tick); else console.log(sum); }
process.nextTick(tick);
