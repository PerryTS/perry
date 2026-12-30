// sizes: 200 1000
// operation: one match replaced by a function, 1000 per unit
const N = Number(process.argv[2] ?? 1);
let text = "";
for (let i = 0; i < 1000; i++) text += `Hello {{name${i % 7}}}, `;
let sum = 0;
for (let r = 0; r < N; r++) sum += text.replace(/\{\{(\w+)\}\}/g, (_m, k: string) => k.toUpperCase() + r).length;
console.log(sum);
