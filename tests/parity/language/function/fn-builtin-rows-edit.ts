// BLTROWS witness: a built-in function object leaves its built-in record
// when an own key is added, redefined or deleted, or its [[Prototype]] is
// relinked; every observer then reads its own store.
function show(label: string, f: any): void {
  const ks = ["prototype", "name", "length", "foo", "call", "bar"];
  console.log(label, Object.getOwnPropertyNames(f).join(","),
    ks.map((k) => (f.hasOwnProperty(k) ? 1 : 0)).join(""),
    ks.map((k) => (k in f ? 1 : 0)).join(""),
    String(f.name), String(f.length), String(f.foo), typeof f.prototype, typeof f.call);
}
function loop(f: any): string {
  let a = 0, b = 0, c = 0;
  for (let i = 0; i < 5000; i++) {
    if (f.hasOwnProperty("foo")) a++;
    if ("name" in f) b++;
    if (f.hasOwnProperty("length")) c++;
  }
  return a + "/" + b + "/" + c;
}
const max: any = Math.max;
const min: any = Math.min;
const keys: any = Object.keys;
const push: any = Array.prototype.push;
const pi: any = parseInt;
const AR: any = Array;
const OB: any = Object;
show("max0", max); console.log(loop(max));
max.foo = 1;
show("max.foo", max); console.log(loop(max));
Object.defineProperty(min, "length", { value: 7 });
show("min.len7", min); console.log(loop(min));
delete keys.name;
show("keys-name", keys); console.log(loop(keys));
Object.defineProperty(push, "name", { get() { return "gp"; } });
show("push.get", push); console.log(loop(push));
Object.setPrototypeOf(pi, { bar: 2, call: 3 });
show("pi.link", pi); console.log(loop(pi), pi.bar, pi.call);
AR.foo = 2;
show("Array.foo", AR); console.log(loop(AR));
delete OB.name;
show("Object-name", OB); console.log(loop(OB));
const desc = Object.getOwnPropertyDescriptor(OB, "prototype")!;
console.log("Object.prototype desc", desc.writable, desc.enumerable, desc.configurable, desc.value === Object.prototype);
try { Object.defineProperty(OB, "prototype", { value: 1 }); console.log("redefine ok"); } catch (e: any) { console.log("redefine", e instanceof TypeError); }
const fresh: any = Math.hypot;
show("hypot", fresh); console.log(loop(fresh));
const bound: any = Math.max.bind(null, 1);
show("bound", bound); console.log(loop(bound));
const MP: any = Map;
const proto = { zz: 1 };
console.log("Map0", "call" in MP, MP.hasOwnProperty("groupBy"), "zz" in MP, MP.hasOwnProperty("prototype"));
Object.setPrototypeOf(MP, proto);
console.log("Map.link", "call" in MP, MP.hasOwnProperty("groupBy"), "zz" in MP, MP.hasOwnProperty("zz"), loop(MP));
const PR: any = Promise;
let pc = 0;
for (let i = 0; i < 5000; i++) if ("call" in PR && "resolve" in PR && !("zz" in PR) && PR.hasOwnProperty("prototype")) pc++;
console.log("Promise", pc);
