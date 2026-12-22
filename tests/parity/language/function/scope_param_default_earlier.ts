// R-SCOPE-PARAM: heap-object parameters that closures capture and write; a
// default reads an earlier parameter (the value slot, before the group exists).
type Box = { v: number; tag: string };
function churn(n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { const junk = [{ i }, [i, i + 1], "x" + i]; s += junk.length; }
  return s;
}
function run(a: Box, b: Box = { v: a.v + 1, tag: a.tag + "'" }, c: Box = b) {
  let count = 0;
  const swap = () => { const t = a; a = b; b = t; count++; };
  const fresh = (n: number) => { a = { v: n, tag: "f" + n }; c = a; count++; };
  churn(3000);
  const first = [a.tag, b.tag, c.tag].join(",");
  swap();
  churn(3000);
  const second = [a.tag, b.tag, c.tag].join(",");
  fresh(7);
  churn(3000);
  return [first, second, a.tag, b.tag, c.tag, a === c, count].join(" ");
}
console.log(run({ v: 1, tag: "a" }));
console.log(run({ v: 1, tag: "a" }, { v: 5, tag: "b" }));
console.log(run({ v: 1, tag: "a" }, undefined, { v: 9, tag: "c" }));
let acc = "";
for (let i = 0; i < 200; i++) acc = run({ v: i, tag: "p" + i });
console.log(acc);
