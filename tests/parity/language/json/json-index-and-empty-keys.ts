// An object with index keys and the key "": its members are read by name.
const objects: any[] = [
  { 2: 0, f: 0, ...{ a: 1 }, "": true, y: 0 },
  { 0: "zero", "": { "": [1], 1: "one" } },
  { "": undefined, 3: 3 },
  { 1: 1, "": { toJSON: (key: string) => `key <${key}>` } },
];
const accessor: any = { 5: 5 };
Object.defineProperty(accessor, "", { enumerable: true, get: () => ({ 1: "x", "": "y" }) });
objects.push(accessor);

for (const o of objects) {
  console.log(JSON.stringify(o));
  console.log(JSON.stringify(o, null, 1));
  console.log(JSON.stringify(o, (_k, v) => v));
  console.log(JSON.stringify(o, ["", "1", "f"]));
  console.log(JSON.stringify([o, o]));
  console.log(Object.keys(o), Object.values(o), Object.entries(o));
  const { "": empty, ...rest } = o;
  console.log(empty, rest, { ...o }, Object.assign({}, o));
  console.log(o[""], o["" + ""], "" in o, structuredClone(Object.keys(o)));
}

const byName = (value: any, name: string) => value[name];
const cells: any[] = [[1, 2], new Map(), "text", "a longer text", 1, () => 1, new Error("e"), class {}, new Uint8Array(2)];
for (const cell of cells) console.log(byName(cell, ""));
console.log(byName(new Proxy({}, { get: (_t, key) => `trap <${String(key)}>` }), ""));
