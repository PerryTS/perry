// The keys of an object are taken before its members are serialized: a member
// that a `toJSON` adds to its holder is not written.
let holder: any;
const make = (): any => ({
  a: 1,
  t: { toJSON() { holder.added = 9; return "t"; } },
  z: 2,
});
const forms: [string, (value: any) => string][] = [
  ["compact", (v) => JSON.stringify(v)],
  ["indented", (v) => JSON.stringify(v, null, 2)],
  ["replacer", (v) => JSON.stringify(v, (_key, value) => value)],
  ["replacer, indented", (v) => JSON.stringify(v, (_key, value) => value, 1)],
  ["list of keys", (v) => JSON.stringify(v, ["a", "t", "added", "z"])],
  ["in an array", (v) => JSON.stringify([v])],
  ["in an object", (v) => JSON.stringify({ v })],
];
for (const [name, form] of forms) {
  holder = make();
  console.log(name, form(holder), holder.added);
  console.log(name, "again", form(holder));
}

const late: any = { get g() { late.added = 1; return 2; }, k: 3 };
console.log(JSON.stringify(late));

const indexed: any = { b: 1, t: { toJSON() { indexed[5] = "five"; indexed.c = 1; return 1; } }, 7: 2 };
console.log(JSON.stringify(indexed));
console.log(JSON.stringify(indexed));

const swapped: any = { t: { toJSON() { delete swapped.b; swapped.c = 4; return 1; } }, b: 2, d: 3 };
console.log(JSON.stringify(swapped));

const items: any[] = [1, { toJSON() { items.push(7); return "x"; } }, 3];
console.log(JSON.stringify(items), items.length);

const own: any = { a: 1, toJSON() { own.added = 5; return own.inner; }, inner: { b: 2 } };
console.log(JSON.stringify(own), own.added);
