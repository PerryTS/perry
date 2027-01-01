// The error of a write that a getter without a setter refuses names the object
// that holds the getter.
const t = (label: string, f: () => unknown) => {
  try { f(); console.log(label, "ok"); } catch (e: any) { console.log(label, e.name, e.message); }
};
class A { get x() { return 1; } static get s() { return 1; } get 0() { return 1; } }
class B extends A {}
const a: any = new A(), b: any = new B(), AA: any = A, BB: any = B;
const S = Symbol("sy");
t("instance", () => { a.x = 1; });
t("computed", () => { const k = "x"; a[k] = 1; });
t("subclass", () => { b.x = 1; });
t("static", () => { AA.s = 1; });
t("inherited static", () => { BB.s = 1; });
t("index", () => { a[0] = 1; });
t("prototype", () => { AA.prototype.x = 1; });
t("symbol", () => { const o: any = { get [S]() { return 1; } }; o[S] = 2; });
t("null prototype", () => { const o: any = Object.create(null, { z: { get() { return 1; } } }); o.z = 2; });
t("inherited", () => { const o: any = Object.create({ get y() { return 1; } }); o.y = 2; });
t("array", () => { const o: any = Object.defineProperty([], "z", { get() { return 1; } }); o.z = 2; });
t("array index", () => { const o: any = Object.defineProperty([], "0", { get() { return 1; } }); o[0] = 2; });
t("function", () => { const o: any = Object.defineProperty(function foo() {}, "z", { get() { return 1; } }); o.z = 2; });
class Long { static get aStaticGetterOfAClassWithALongSourceText() { return "a text that takes the class over the length that V8 prints"; } static other() {} }
t("long source", () => { (Long as any).aStaticGetterOfAClassWithALongSourceText = 1; });
t("Map size", () => { (new Map() as any).size = 1; });
t("Set size", () => { (new Set() as any).size = 1; });
t("typed array length", () => { (new Uint8Array(2) as any).length = 1; });
t("RegExp source", () => { (/a/ as any).source = 1; });
t("ArrayBuffer byteLength", () => { (new ArrayBuffer(2) as any).byteLength = 1; });
t("Symbol description", () => { (Object(Symbol("q")) as any).description = 1; });
t("compound", () => { a.x += 1; });
t("assign", () => { Object.assign(a, { x: 1 }); });
t("generic push", () => { Array.prototype.push.call({ get length() { return 0; } } as any, 1); });
t("generic push on an instance", () => { class L { get length() { return 0; } } Array.prototype.push.call(new L() as any, 1); });
// A definition an element of a typed array refuses.
t("element read-only", () => Object.defineProperty(Buffer.from("ab"), "0", { value: 7, writable: false }));
t("element past the end", () => Object.defineProperty(Buffer.from("ab"), "5", { value: 7 }));
t("freeze Buffer", () => Object.freeze(Buffer.from("ab")));
