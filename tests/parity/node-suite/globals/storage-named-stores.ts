// parity-node-argv: --experimental-webstorage --localstorage-file=$TMPDIR/storage_named_stores.sqlite
// Every kind of store on a Storage area, first and repeated, is setItem.
const st: any = localStorage;
const ks = ["a", "b", "c"];
function put(o: any, k: string, v: any) { o[k] = v; }
function named(o: any, v: any) { o.name1 = v; }
const show = (l: string, k: string) => console.log(l, JSON.stringify(st[k]), JSON.stringify(st.getItem(k)), st.length, k in st);
st.clear();
put(st, 7 as any, "n1"); put(st, 7 as any, "n2"); show("number key", "7"); st.clear();
put(st, ks[0], 1); put(st, ks[0], 2); show("keyed", ks[0]);
named(st, 1); named(st, 2); named(st, 3); show("named", "name1");
st[ks[0]]++; show("++", ks[0]); st.name1++; show("named ++", "name1");
delete st[ks[0]]; show("deleted", ks[0]); put(st, ks[0], "x"); put(st, ks[0], "y"); show("again", ks[0]);
Object.assign(st, { b: 1 }); Object.assign(st, { b: 2 }); show("assign", ks[1]);
console.log(Reflect.set(st, "c", "1"), Reflect.set(st, "c", "2")); show("Reflect.set", ks[2]);
Object.defineProperty(st, "c", { value: "3", writable: true, enumerable: true, configurable: true }); show("define", ks[2]);
Object.defineProperty(st, "d", { value: "3", writable: true, enumerable: true, configurable: true }); show("define new", "d");
for (st[ks[1]] of ["p", "q"]); show("for of", ks[1]);
({ v: st[ks[1]] } = { v: "r" } as any); show("pattern", ks[1]);
sessionStorage.k = "1" as any; const se: any = sessionStorage; put(se, "k", 2); put(se, "k", 3); console.log(se.getItem("k"), se.k);
st.setItem("a", "set"); show("setItem", "a");
console.log(Object.keys(st).sort().join());
const define = (label: string, d: PropertyDescriptor) => {
  Object.defineProperty(st, "e", d);
  console.log(label, JSON.stringify(st.e), st.getItem("e"), JSON.stringify(Object.getOwnPropertyDescriptor(st, "e")));
};
define("define read-only", { value: "b", writable: false, enumerable: true, configurable: true });
define("define again", { value: 5 });
define("define getter", { get() { return 1; }, enumerable: true, configurable: true });
const wrapped: any = new Proxy(st, {});
put(wrapped, ks[0], 1); put(wrapped, ks[0], 2); console.log("proxy", wrapped.a, st.getItem("a"));
st.clear();
// A refused freeze of one area changes no later store of the other.
try { Object.freeze(st); } catch {}
try { st.setItem("a", "b"); } catch {}
console.log("same area", st.getItem("a"));
se.q = "1"; put(se, "q", "2"); console.log("other area", sessionStorage.getItem("q"));
sessionStorage.clear();
