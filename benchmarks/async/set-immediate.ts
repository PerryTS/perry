// sizes: 50 350
// operation: one setImmediate, 1000 per unit
const N = Number(process.argv[2] ?? 1);
let left = N * 1000, sum = 0;
function tick() { sum += left; if (--left > 0) setImmediate(tick); else console.log(sum); }
setImmediate(tick);
