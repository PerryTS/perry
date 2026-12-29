// callee stores parameter 1 into parameter 0: Kept. Sabotage fate:put#1 -> holder an object (worklist drain).
// `held` makes `box` a module variable: a root the collector can prove.
function put(box: { item: { v: number } | null }, o: { v: number }): number { box.item = o; return o.v; }
const box: { item: { v: number } | null } = { item: null };
function held(): number { return box.item ? box.item.v : -1; }
let s = 0;
for (let i = 0; i < 3; i++) { s += put(box, { v: i + 10 }); }
console.log(s, held());
