// sizes: 100 800
// operation: one key set, read and deleted in a Map, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const m = new Map<string, { id: number }>();
const keys = Array.from({ length: 1000 }, (_, i) => "session:" + i);
let sum = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) { m.set(keys[i], { id: i }); if (i >= 100) { const old = keys[i - 100]; sum += m.get(old)!.id; m.delete(old); } }
console.log(sum, m.size);
