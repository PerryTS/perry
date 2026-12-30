// sizes: 20000 200000
// operation: one object of 8 values written as JSON and parsed
const N = Number(process.argv[2] ?? 1);
const row = { id: 0, name: "item", tags: ["a", "b"], owner: { id: 7, admin: false }, at: null };
let sum = 0;
for (let i = 0; i < N; i++) { row.id = i; const text = JSON.stringify(row); const back = JSON.parse(text); sum += text.length + back.id + back.tags.length; }
console.log(sum);
