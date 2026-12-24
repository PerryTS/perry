// `push` on a sealed or non-extensible array throws at every site, also when
// the array carries a named property: that receiver takes another path than a
// plain one, and there the push returned the old length.
const report = (name: string, f: () => any) => {
  try { console.log(name, "|", String(f())); } catch (e: any) { console.log(name, "|", e.name, e.message); }
};
const named = (a: any) => { a.tag = 1; return a; };
const pushes: [string, (a: any, k: any) => any][] = [
  ["any[]", (a: any[], k: any) => a.push(k)], ["any", (a: any, k: any) => a.push(k)], ["number[]", (a: number[], k: number) => a.push(k)],
  ["statement", (a: any[], k: any) => { a.push(k); return a.length; }], ["spread", (a: any[], ...k: any[]) => a.push(...k)], ["two", (a: any[], k: any) => a.push(k, k)],
];
const makers: [string, () => any][] = [
  ["plain", () => [1, 2]], ["named", () => named([1, 2])], ["named empty", () => named([])], ["named strings", () => named(["a", "b"])],
  ["named room", () => { const a = named([1, 2, 3, 4, 5]); a.pop(); return a; }], ["symbol key", () => { const a: any = [1, 2]; a[Symbol("s")] = 1; return a; }],
];
const locks: [string, (a: any) => any][] = [
  ["open", (a) => a], ["frozen", Object.freeze], ["sealed", Object.seal], ["no extensions", Object.preventExtensions],
  ["fixed length", (a) => Object.defineProperty(a, "length", { writable: false })],
];
for (const [mn, make] of makers) for (const [ln, lock] of locks) for (const [pn, push] of pushes) {
  const a = lock(make());
  report(`${mn}, ${ln}, ${pn}`, () => push(a, 7));
  console.log(a.length, Object.keys(a).join());
}
