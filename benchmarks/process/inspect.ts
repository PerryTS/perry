// sizes: 5000 40000
// operation: one object of 8 values printed with util.inspect
import { inspect } from "node:util";
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let i = 0; i < N; i++) sum += inspect({ id: i, name: "item", tags: ["a", "b"], owner: { id: 7, admin: false }, at: null }).length;
console.log(sum);
