// Instances that share a table hand out one function object per function, also while a call runs.
const text = (s: string) => [s.length, ...Buffer.from(s)];
const section = (id: number, bytes: number[]) => [id, bytes.length, ...bytes];
// (module
//   (import "e" "t" (table 2 funcref)) (import "e" "back" (func))
//   (func (export "f") (result i32) i32.const n)
//   (func (export "run") (result i32) (call 0) (call_indirect (result i32) (i32.const 1)))
//   (elem (i32.const 0) 1))
const compiled = (n: number) => new WebAssembly.Module(new Uint8Array([
  0, 97, 115, 109, 1, 0, 0, 0,
  ...section(1, [2, 0x60, 0, 1, 0x7f, 0x60, 0, 0]),
  ...section(2, [2, ...text("e"), ...text("t"), 1, 0x70, 0, 2, ...text("e"), ...text("back"), 0, 1]),
  ...section(3, [2, 0, 0]),
  ...section(7, [2, ...text("f"), 0, 1, ...text("run"), 0, 2]),
  ...section(9, [1, 0, 0x41, 0, 0x0b, 1, 1]),
  ...section(10, [2, 4, 0, 0x41, n, 0x0b, 9, 0, 0x10, 0, 0x41, 1, 0x11, 0, 0, 0x0b]),
]));
const t: any = new WebAssembly.Table({ element: "anyfunc", initial: 2 });
const start = (n: number, back: () => void) =>
  new WebAssembly.Instance(compiled(n), { e: { t, back } }).exports as any;

let depth = 0;
const a = start(7, () => {
  console.log("running:", depth, t.get(0) === a.f, t.get(1) === null, t.length);
  t.set(1, t.get(0));
  t.grow(1, a.run);
  if (depth++ === 0) console.log("called back:", a.run());
  t.set(1, t.get(0));
});
console.log(a.run(), t.get(1) === a.f, t.get(2) === a.run, t.get(3) === a.run, t.length);

const b = start(9, () => console.log("b runs", t.get(0) === b.f, t.get(1) === a.f));
console.log(b.run(), b.f === a.f);

// No name keeps this instance: the table does.
let calls = 0;
(() => { start(5, () => { calls++; t.set(1, t.get(0)); }); })();
for (let i = 0; i < 200; i++) start(6, () => {});
(() => { t.set(2, start(4, () => { calls++; }).run); })();
let churn: unknown[] = [];
for (let i = 0; i < 200000; i++) churn = [churn.length, { i }];
const gone = t.get(0);
console.log(gone(), gone === t.get(0), t.get(2)(), calls, t.get(2) === t.get(2));
