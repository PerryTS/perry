// sizes: 40 320
// operation: one array of 1000 names sorted with localeCompare
const N = Number(process.argv[2] ?? 1);
const names = Array.from({ length: 1000 }, (_, i) => ["Zoe", "alvaro", "Bob", "emile", "carla"][i % 5] + ((i * 7919) % 1009));
let sum = 0;
for (let r = 0; r < N; r++) { const a = names.slice().sort((x, y) => x.localeCompare(y)); sum += a[r % 1000].length + a[999].length; }
console.log(sum);
