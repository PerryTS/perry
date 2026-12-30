// sizes: 500 5000
// operation: one date parsed, moved and written
import dayjs from "dayjs";
import utc from "dayjs/plugin/utc.js";
const N = Number(process.argv[2] ?? 1);
dayjs.extend(utc);
let sum = 0;
for (let r = 0; r < N; r++) {
  const d = dayjs.utc("2024-02-29T10:20:30Z").add(r % 400, "day").add(r % 13, "hour");
  sum += d.format("YYYY-MM-DD HH:mm:ss ddd MMM").length + (d.valueOf() % 1000003);
}
console.log(sum);
