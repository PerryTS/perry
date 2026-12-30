// sizes: 8000 60000
// operation: one object and one array taken apart, 1000 per unit
const N = Number(process.argv[2] ?? 1);
interface Row { id: number; pos: [number, number]; name?: string }
const rows: Row[] = Array.from({ length: 1000 }, (_, i) => (i % 2 ? { id: i, pos: [i, 2] } : { id: i, pos: [i, 3], name: "row" }));
const take = ({ id, pos: [x, y], name = "none" }: Row) => id + x * y + name.length;
let sum = 0;
for (let r = 0; r < N; r++) for (const row of rows) sum += take(row);
console.log(sum);
