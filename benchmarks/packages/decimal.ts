// sizes: 500 5000
import Decimal from "decimal.js";
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) {
  const amount = new Decimal(1000 + (r % 997)).plus("0.37").times(new Decimal(r % 17).div(1200).plus(1).pow(12));
  sum += amount.div(7).sqrt().toFixed(20).length + Number(amount.toFixed(2));
}
console.log(sum);
