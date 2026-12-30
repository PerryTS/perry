// sizes: 500 5000
// operation: one date parsed, moved and written
import { parseISO, addDays, addMonths, format } from "date-fns";
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) {
  const d = addMonths(addDays(parseISO("2024-02-29T10:20:30Z"), r % 400), r % 5);
  sum += format(d, "yyyy-MM-dd HH:mm:ss EEE MMM do").length + (d.getTime() % 1000003);
}
console.log(sum);
