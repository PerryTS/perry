// R-SCOPE-PARAM: recursion; every activation has its own scope object, and the
// closures of an outer and an inner activation stay live together.
function churn(n: number) { let k: unknown[] = []; for (let i = 0; i < n; i++) k = [k.length, { i }]; return k.length; }
type Cell = { depth: number; name: string };
type Pair = { get: () => string; set: (c: Cell) => void };
function build(cell: Cell, depth: number, out: Pair[]): number {
  let writes = 0;
  const get = () => cell.name + "@" + cell.depth + "#" + writes;
  const set = (c: Cell) => { cell = c; writes++; };
  out.push({ get, set });
  if (depth === 0) return 1;
  churn(400);
  const below = build({ depth: depth - 1, name: cell.name + depth }, depth - 1, out);
  set({ depth: cell.depth, name: cell.name.toUpperCase() });
  churn(400);
  return below + 1 + writes;
}
const pairs: Pair[] = [];
console.log(build({ depth: 6, name: "r" }, 6, pairs));
console.log(pairs.map((p) => p.get()).join(" "));
pairs[1].set({ depth: -1, name: "inner" });
pairs[5].set({ depth: -5, name: "five" });
pairs[5].set({ depth: -6, name: "six" });
churn(5000);
console.log(pairs.map((p) => p.get()).join(" "));
function fib(n: { v: number }, memo: Map<number, number>): number {
  let calls = 0;
  const dec = () => { calls++; n = { v: n.v - 1 }; return n; };
  if (n.v < 2) return n.v;
  const hit = memo.get(n.v);
  if (hit !== undefined) return hit;
  const key = n.v;
  const r = fib(dec(), memo) + fib(dec(), memo) + calls - 2;
  memo.set(key, r);
  return r;
}
console.log(fib({ v: 30 }, new Map()));
