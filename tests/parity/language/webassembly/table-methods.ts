// WebAssembly.Table hands out the exported function objects and rejects what lies outside.
const text = (s: string) => [s.length, ...Buffer.from(s)];
const section = (id: number, bytes: number[]) => [id, bytes.length, ...bytes];
const header = [0, 97, 115, 109, 1, 0, 0, 0];
// (module
//   (table (export "t") 2 4 funcref) (memory (export "m") 1 3)
//   (func (export "f") (export "same") (result i32) i32.const 7)
//   (func (export "g") (param i32) (result i32) local.get 0)
//   (func (export "call") (param i32) (result i32) (call_indirect (result i32) (local.get 0)))
//   (func (export "clear") (param i32) (table.set 0 (local.get 0) (ref.null func)))
//   (elem (i32.const 0) 0))
const bytes = new Uint8Array([
  ...header,
  ...section(1, [3, 0x60, 0, 1, 0x7f, 0x60, 1, 0x7f, 1, 0x7f, 0x60, 1, 0x7f, 0]),
  ...section(3, [4, 0, 1, 1, 2]),
  ...section(4, [1, 0x70, 1, 2, 4]),
  ...section(5, [1, 1, 1, 3]),
  ...section(7, [
    7, ...text("t"), 1, 0, ...text("m"), 2, 0, ...text("f"), 0, 0, ...text("same"), 0, 0,
    ...text("g"), 0, 1, ...text("call"), 0, 2, ...text("clear"), 0, 3,
  ]),
  ...section(9, [1, 0, 0x41, 0, 0x0b, 1, 0]),
  ...section(10, [
    4, 4, 0, 0x41, 7, 0x0b, 4, 0, 0x20, 0, 0x0b, 7, 0, 0x20, 0, 0x11, 0, 0, 0x0b,
    8, 0, 0x20, 0, 0xd0, 0x70, 0x26, 0, 0x0b,
  ]),
]);
// (module (func (import "e" "f") (result i32)) (export "again" (func 0)))
const forwarding = new Uint8Array([
  ...header,
  ...section(1, [1, 0x60, 0, 1, 0x7f]),
  ...section(2, [1, ...text("e"), ...text("f"), 0, 0]),
  ...section(7, [1, ...text("again"), 0, 0]),
]);
const attempt = (label: string, run: () => unknown) => {
  try {
    console.log(label, run());
  } catch (error: any) {
    console.log(label, error.name, error instanceof RangeError, error.message);
  }
};
const module = new WebAssembly.Module(bytes);
const instance = new WebAssembly.Instance(module);
const { t, m, f, same, call, clear, g } = instance.exports as any;
console.log("identity:", t.get(0) === f, f === same, t.get(0) === t.get(0), t.get(1), t.length, t.get(0)());
const again = (new WebAssembly.Instance(new WebAssembly.Module(forwarding), { e: { f } }).exports as any).again;
console.log("forwarded:", again === f, again());
t.set(1, f);
console.log("set:", t.get(1) === f, call(1));
clear(1);
console.log("cleared by wasm:", t.get(1));
attempt("set null:", () => (t.set(0, null), t.get(0)));
attempt("set one argument:", () => (t.set(0, f), t.set(0), t.get(0)));
attempt("set undefined:", () => t.set(0, undefined));
attempt("set plain function:", () => t.set(0, () => 1));
attempt("set outside:", () => t.set(9, null));
attempt("set nothing:", () => t.set());
attempt("get outside:", () => t.get(2));
attempt("get negative:", () => t.get(-1));
attempt("get nothing:", () => t.get());
attempt("get too large:", () => t.get(2 ** 32));
attempt("get converted:", () => [t.get("0"), t.get(0.9)].join());
attempt("get of another object:", () => t.get.call({}, 0));
attempt("grow undefined:", () => t.grow(1, undefined));
attempt("grow:", () => [t.grow(1), t.length, t.get(2)].join());
attempt("grow with a function:", () => [t.grow(1, g), t.length, t.get(3) === g].join());
attempt("grow beyond the maximum:", () => t.grow(1));
console.log("length:", t.length);

const own: any = new WebAssembly.Table({ element: "anyfunc", initial: 1, maximum: 2 });
attempt("own:", () => [own.get(0), (own.set(0, g), own.get(0) === g), own.get(0)(5)].join());
attempt("own outside:", () => own.get(1));
attempt("own grow:", () => [own.grow(1), own.length].join());
attempt("own grow beyond:", () => own.grow(1));
const refs: any = new WebAssembly.Table({ element: "externref", initial: 1 });
attempt("externref:", () => (refs.set(0, "x"), refs.get(0)));
attempt("externref one argument:", () => (refs.set(0), refs.get(0)));
attempt("externref outside:", () => refs.get(1));
attempt("externref grow:", () => [refs.grow(1), refs.grow(1, null), String(refs.get(1)), String(refs.get(2))].join());
attempt("maximum below initial:", () => new WebAssembly.Table({ element: "anyfunc", initial: 3, maximum: 2 }));

const all: any[] = [t, own, m, instance, module, new WebAssembly.Global({ value: "i32" }, 1)];
for (const value of all) {
  console.log(String(value), Object.prototype.toString.call(value), value[Symbol.toStringTag], Object.keys(value).length);
}
const result: any = await WebAssembly.instantiate(bytes);
console.log(String(result.module), String(result.instance), result.instance instanceof WebAssembly.Instance);
console.log(Object.getOwnPropertyDescriptor(WebAssembly.Table.prototype, Symbol.toStringTag));

const methods: any = WebAssembly.Table.prototype;
console.log(methods.get.length, methods.set.length, methods.grow.length);
