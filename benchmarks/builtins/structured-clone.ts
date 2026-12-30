// sizes: 8000 60000
// operation: one object of 8 values copied with structuredClone
const N = Number(process.argv[2] ?? 1);
const base = { id: 1, name: "item", tags: ["a", "b"], owner: { id: 7, admin: false }, at: new Date(0) };
let sum = 0;
for (let i = 0; i < N; i++) { base.id = i; const copy = structuredClone(base); sum += copy.id + copy.tags.length + copy.owner.id; }
console.log(sum);
