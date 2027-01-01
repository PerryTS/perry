// parity-gc: stress
// More arguments than registers: the spread array is garbage once the call has
// copied it, so the argument cells are all that names the values.
const make = (count: number, tag: string) => Array.from({ length: count }, (_, i) => ({ text: tag.repeat(8) + i }));
const churn = () => {
  let last = "";
  for (let i = 0; i < 200; i++) last = "x".repeat(20) + i;
  return last.length;
};
type Item = { text: string };
function rest(first: Item, second: Item, ...others: Item[]) {
  const made = churn();
  return [made, first.text, second.text, others.length, others[0].text, others[others.length - 1].text].join();
}
function everything(this: Item, first: Item) {
  churn();
  return [this.text, first.text, arguments.length, arguments[arguments.length - 1].text].join();
}
function named(
  a: Item, b: Item, c: Item, d: Item, e: Item, f: Item, g: Item, h: Item, i: Item, j: Item,
  k: Item, l: Item, m: Item, n: Item, o: Item, p: Item, q: Item, r: Item, s = { text: String(churn()) }, t = a,
) {
  churn();
  return [a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p, q, r, s, t].map((item) => item.text).join();
}
for (const count of [15, 16, 17, 40]) {
  console.log(count, rest(...(make(count, "r") as [Item, Item])));
  console.log(count, rest({ text: "own" + count }, ...(make(count, "s") as [Item])));
  const holder = { text: "this" + count, everything };
  console.log(count, holder.everything(...(make(count, "a") as [Item])));
}
console.log(named(...(make(18, "n") as Parameters<typeof named>)));
console.log(rest.apply(null, make(30, "p") as [Item, Item]));
