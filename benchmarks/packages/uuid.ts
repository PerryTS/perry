// sizes: 5000 50000
import { v4, validate } from "uuid";
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) {
  if (validate(v4())) sum++;
}
console.log(sum);
