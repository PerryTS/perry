// Getters and setters of an accessor literal see `this` and their closure;
// descriptors, spread, Object.assign and JSON.stringify read the pair.
function counter(start: number) {
  let n = start;
  const box = {
    step: 2,
    get value() { return n; },
    set value(v: number) { n = v; },
    get next() { n += this.step; return n; },
    label: "c" + start,
  };
  return box;
}
const c = counter(10);
console.log(c.value, c.next, c.next, c.value);
c.value = 1;
c.step = 5;
console.log(c.next, c.label);

const borrowed = Object.create(c);
borrowed.step = 100;
console.log(borrowed.next, c.value);

const descs = Object.getOwnPropertyDescriptors(c);
for (const k of Object.keys(descs)) {
  const d: any = (descs as any)[k];
  console.log(k, "get" in d ? typeof d.get : "-", "set" in d ? typeof d.set : "-",
    "value" in d ? String(d.value) : "-", d.writable, d.enumerable, d.configurable);
}

const spread = { ...c };
console.log(Object.keys(spread).join(","), JSON.stringify(spread));
console.log(typeof Object.getOwnPropertyDescriptor(spread, "value")!.value);
const assigned = Object.assign({}, c);
console.log(JSON.stringify(assigned));
console.log(JSON.stringify(c));
console.log(JSON.stringify({ get z() { return undefined; }, y: 1, get w() { return [1, { q: 2 }]; } }));

// Redefining and deleting an accessor of a literal.
delete (c as any).next;
console.log(Object.keys(c).join(","), (c as any).next);
Object.defineProperty(c, "value", { value: 42, writable: false });
console.log(c.value, Object.getOwnPropertyDescriptor(c, "value")!.enumerable);

// Many births in a loop with allocation between slot fills.
const all: any[] = [];
for (let i = 0; i < 2000; i++) {
  all.push({ s: "k" + i, get t() { return this.s + "!"; }, arr: new Array(8).fill(i), o: { i } });
}
let sum = 0;
for (const o of all) sum += o.arr[3] + o.o.i + o.t.length;
console.log(sum, all[1999].t);
