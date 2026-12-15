// A builtin function born without a props bag (its name and length come from
// its body info) survives full collections, and a later own define or delete
// births the bag with `length` and `name` intact. The twin runs the same
// sequence on functions whose bag was born first: the output is identical.

const gc = () => (globalThis as any).gc?.();

const report = (label: string, f: any) => {
  const d = (k: string) => JSON.stringify(Object.getOwnPropertyDescriptor(f, k));
  console.log(label, JSON.stringify(f.name), f.length, JSON.stringify(Object.getOwnPropertyNames(f)), d("name"), d("length"));
};

function sequence(label: string, f: any) {
  report(label + " start", f);
  gc();
  let junk: any[] = [];
  for (let i = 0; i < 20000; i++) junk.push({ i, s: "x" + i });
  junk = [];
  gc();
  report(label + " after gc", f);
  f.extra = 1;
  report(label + " after define", f);
  gc();
  console.log(label, "delete name", delete f.name, JSON.stringify(f.name), JSON.stringify(Object.getOwnPropertyNames(f)));
  gc();
  console.log(label, "toString", String(f));
}

// Pre-births the bag: an own key defined and removed again.
const bornBag = (f: any) => {
  Object.defineProperty(f, "tmp", { value: 1, configurable: true });
  delete f.tmp;
  return f;
};

const pairs: [string, any, any][] = [
  ["static", Object.keys, bornBag(Object.values)],
  ["proto", Object.prototype.isPrototypeOf, bornBag(Object.prototype.propertyIsEnumerable)],
  ["regex", (RegExp.prototype as any)[Symbol.split], bornBag((RegExp.prototype as any)[Symbol.search])],
];
for (const [label, bagless, born] of pairs) {
  sequence(label + " bagless", bagless);
  sequence(label + " born", born);
}
