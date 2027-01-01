// Old objects receive young values through a key-add: the young values must
// survive later collections (the store must be remembered).
const olds: any[] = [];
for (let i = 0; i < 3000; i++) olds.push({ id: i });
for (let r = 0; r < 30; r++) { const junk: any[] = []; for (let i = 0; i < 20000; i++) junk.push({ r, i }); }
function add(o: any, v: any) { o.young = v; }
for (let i = 0; i < 3000; i++) add(olds[i], { v: i, arr: [i, i] });
for (let r = 0; r < 30; r++) { const junk: any[] = []; for (let i = 0; i < 20000; i++) junk.push({ r, i, s: "x" + i }); }
let s = 0; for (const o of olds) s += o.young.v + o.young.arr[1];
console.log(s, Object.keys(olds[7]).join(","));
