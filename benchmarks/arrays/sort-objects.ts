// sizes: 300 1800
// operation: one array of 1000 objects sorted by two keys
const N = Number(process.argv[2] ?? 1);
interface Row { name: string; age: number }
let seed = 1;
const base: Row[] = [];
for (let i = 0; i < 1000; i++) { seed = (seed * 1103515245 + 12345) % 2147483648; base.push({ name: "name" + (seed % 5000), age: seed % 90 }); }
let sum = 0;
for (let r = 0; r < N; r++) { const a = [...base].sort((x, y) => x.age - y.age || (x.name < y.name ? -1 : x.name > y.name ? 1 : 0)); sum += a[r % 1000].age; }
console.log(sum);
