// sizes: 100 400
// operation: one log line taken apart by a RegExp, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const lines: string[] = [];
for (let i = 0; i < 1000; i++) lines.push(`2026-12-${10 + (i % 20)} 10:00:0${i % 10} INFO request id=${i} path=/api/items/${i} ms=${i % 300}`);
const re = /^(\d{4})-(\d{2})-(\d{2}) \S+ (\w+) .*id=(\d+) path=(\S+) ms=(\d+)$/;
let sum = 0;
for (let r = 0; r < N; r++) for (const l of lines) { const m = re.exec(l); if (m) sum += Number(m[7]) + m[6].length; }
console.log(sum);
