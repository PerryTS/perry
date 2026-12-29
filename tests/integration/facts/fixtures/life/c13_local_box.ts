// c3 with the box in a local of a running function: only a stack word leads to it.
// Sabotage fate:put#1 -> counted in `stack_only`, not reported.
function put(box: { item: { v: number } | null }, o: { v: number }): number { box.item = o; return o.v; }
function run(n: number): number {
  const box: { item: { v: number } | null } = { item: null };
  let s = 0;
  for (let i = 0; i < n; i++) { s += put(box, { v: i + 10 }); }
  return s + box.item!.v;
}
console.log(run(3));
