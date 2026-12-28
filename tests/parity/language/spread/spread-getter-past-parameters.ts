// A spread reads every element of its operand, also those no parameter takes.
// Index 0 is an element a parameter takes, index 1 the first one past them.
// `__defineGetter__` keeps the array's iterator provably intrinsic, so the
// calls keep the direct read of their parameters.
function first(a?: any): any {
  return a;
}
function none(): string {
  return "none";
}
const one = (a?: any): any => a;
class C {
  m(a?: any): any {
    return a;
  }
}
let hits = 0;
const list = (index: number): any => {
  const source: any = [1, 2, 3];
  source.__defineGetter__(index, () => ++hits * 10);
  return source;
};
const report = (label: string, value: any): void => {
  console.log(label, value, hits);
  hits = 0;
};
for (const index of [0, 1]) {
  const source = list(index) as [any];
  const c = new C();
  const alias = first;
  const nothing: any = none;
  report(`${index} declaration`, first(...source));
  report(`${index} declaration, prefix`, (first as any)(0, ...source));
  report(`${index} no parameter`, (none as any)(...source));
  report(`${index} method`, c.m(...source));
  report(`${index} alias`, alias(...source));
  report(`${index} alias, no parameter`, nothing(...source));
  report(`${index} arrow`, one(...source));
}
// Each step reads the length again and then the element, with the array as
// the getter's `this`. When a getter throws, the call does not happen.
const changing = (change: (source: any) => void): any => {
  const source: any = [1, 2, 3, 4];
  source.__defineGetter__(1, function (this: any) {
    hits += this === source ? 1 : 100;
    change(source);
    return 2;
  });
  source.__defineGetter__(3, () => ++hits);
  return source;
};
const changes: [string, (source: any) => void][] = [
  ["unchanged", () => {}],
  ["shrinks", (source) => { source.length = 3; }],
  ["grows", (source) => { source.push(5); source.__defineGetter__(4, () => (hits += 10)); }],
  ["throws", () => { throw new RangeError("getter"); }],
];
const attempt = (run: () => any): any => {
  try {
    return run();
  } catch (e) {
    return (e as Error).name;
  }
};
for (const [name, change] of changes) {
  report(`${name} declaration`, attempt(() => first(...(changing(change) as [any]))));
  report(`${name} method`, attempt(() => new C().m(...(changing(change) as [any]))));
}
const plain = [7, 8] as unknown as [any];
report("no getter", `${first(...plain)} ${new C().m(...plain)} ${one(...plain)}`);
export {};
