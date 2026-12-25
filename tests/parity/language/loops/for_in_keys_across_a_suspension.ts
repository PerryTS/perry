// A `for...in` whose body awaits or yields visits every key, whatever way the
// object got its keys.
const filled = (values: number[]) => {
  const target: Record<string, number> = {};
  values.forEach((value, i) => { target["p" + i] = value; });
  return target;
};
const large: Record<string, number> = {};
for (let i = 0; i < 40; i++) large["k" + i] = i;
delete large.k3;
const optional: { a: number; b?: number; c: number } = { a: 1, c: 3 };
Object.defineProperty(optional, "hidden", { value: 9, enumerable: false });
const inherited = Object.create({ base: 1 });
inherited.own = 2;
const targets: Record<string, any> = {
  literal: { a: 1, b: 2, c: 3 }, first: filled([1, 2, 3]), second: filled([4, 5, 6]), large, optional, inherited, array: [7, 8],
};

async function awaited(target: any) {
  const out: string[] = [];
  for (const key in target) { out.push(key); await null; out.push(key + target[key]); }
  return out.join();
}
function* yielded(target: any) {
  for (const key in target) { yield key; yield target[key]; }
}
function* built(values: number[]) {
  const target: Record<string, number> = {};
  values.forEach((value, i) => { target["p" + i] = value; });
  for (const key in target) yield key + target[key];
}
async function changed(target: any) {
  const out: string[] = [];
  for (const key in target) { out.push(key); await null; delete target.b; target.late = 1; }
  return out.join();
}
for (const name in targets) {
  console.log(name, await awaited(targets[name]));
  console.log(name, [...yielded(targets[name])].join());
}
console.log([...built([1, 2, 3])].join(), [...built([4, 5, 6])].join());
console.log(await changed({ a: 1, b: 2, c: 3 }), await changed(filled([1, 2])));
