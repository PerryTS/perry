// A property is deleted and added again; other objects with the same keys keep their own values.
type Values = [any, any, any];
const show = (v: any): string => JSON.stringify(v) ?? String(v);
const copy = (v: any) => JSON.parse(JSON.stringify(v));

const first: Record<string, (v: Values) => any> = {
  parsed: (v) => copy({ a: v[0], b: v[1], c: v[2] }),
  spread: (v) => ({ ...copy({ a: v[0], b: v[1], c: v[2] }) }),
  cloned: (v) => structuredClone({ a: v[0], b: v[1], c: v[2] }),
  entries: (v) => Object.fromEntries([["a", v[0]], ["b", v[1]], ["c", v[2]]]),
  rest: (v) => { const { z, ...others } = { z: 1, a: v[0], b: v[1], c: v[2] }; return others; },
  literal: (v) => ({ a: v[0], b: v[1], c: v[2] }),
  empty: (v) => { const o: any = {}; o.a = v[0]; o.b = v[1]; o.c = v[2]; return o; },
};

const b = "b".slice(), c = "c".slice(), a = "a".slice();
const others: Record<string, (v: Values) => any> = {
  assigned: (v) => { const o: any = {}; o.b = v[1]; o.c = v[2]; o.a = v[0]; return o; },
  computed: (v) => ({ [b]: v[1], [c]: v[2], [a]: v[0] }),
  parsed: (v) => { const o = copy({ b: v[1], c: v[2] }); o.a = v[0]; return o; },
  spread: (v) => { const o: any = { ...{ b: v[1], c: v[2] } }; o.a = v[0]; return o; },
  entries: (v) => { const o: any = Object.fromEntries([["b", v[1]], ["c", v[2]]]); o.a = v[0]; return o; },
  rest: (v) => { const { z, ...o } = { z: 1, b: v[1], c: v[2] } as any; o.a = v[0]; return o; },
  defined: (v) => {
    const o: any = {};
    for (const [key, value] of [["b", v[1]], ["c", v[2]], ["a", v[0]]] as [string, any][])
      Object.defineProperty(o, key, { value, writable: true, enumerable: true, configurable: true });
    return o;
  },
  reflect: (v) => { const o: any = {}; Reflect.set(o, "b", v[1]); Reflect.set(o, "c", v[2]); Reflect.set(o, "a", v[0]); return o; },
  copied: (v) => Object.assign({ b: v[1], c: v[2] } as any, { a: v[0] }),
};

const values: Record<string, Values> = {
  numbers: [1, 2, 3],
  fractions: [1.5, 2.5, 3.5],
  strings: ["first", "second", "third"],
  booleans: [true, false, true],
  objects: [{ n: 1 }, { n: 2 }, { n: 3 }],
  mixed: [1, "second", null],
};

for (const [kind, v] of Object.entries(values)) for (const [from, make] of Object.entries(first)) {
  const o = make(v);
  delete o.a;
  o.a = v[0];
  console.log(kind, from, show(o), Object.keys(o).join());
  for (const [how, other] of Object.entries(others)) {
    const p = other(v), q = other([v[2], v[1], v[0]]);
    console.log(kind, from, how, p.a === v[0] || show(p.a) === show(v[0]), show(p), Object.keys(p).join(), show(q.a), show({ ...q }));
  }
}

// Deleting and adding in turn.
const turn: any = copy({ a: 1, b: 2, c: 3 });
for (let i = 0; i < 4; i++) {
  delete turn.a; turn.a = "a" + i;
  delete turn.b; delete turn.c; turn.c = i; turn.b = i + 0.5;
  console.log("turn", i, show(turn), turn.a, turn.b, turn.c);
}
delete turn.a; delete turn.b; delete turn.c;
console.log("empty", show(turn), Object.keys(turn).length);
turn.d = "d"; turn.b = "b"; turn.a = "a"; turn.e = "e";
console.log("again", show(turn), Object.entries(turn).join(";"));
