// sizes: 20 160
// operation: one AsyncLocalStorage.run with a read after an await, 1000 per unit
import { AsyncLocalStorage } from "node:async_hooks";
const N = Number(process.argv[2] ?? 1);
const als = new AsyncLocalStorage<{ id: number }>();
let sum = 0;
async function handler() { await null; sum += als.getStore()!.id; }
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) await als.run({ id: i }, handler);
console.log(sum);
