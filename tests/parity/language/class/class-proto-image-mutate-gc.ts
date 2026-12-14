// R-CLASS-PROTO-IMAGE: later writes to a prototype born on an image key list
// cell. No collector traces an image cell unless a barriered store put it in
// the image remembered set, so a mutation must not write into the cell: it
// copies the keys to the heap (an overflow table, or a new canonical backing).
// A: delete a method, then add run-time computed keys and non-registered
// Symbols, change attributes with defineProperty. B: the same additions
// without a delete (the shared-layout extension of the cell), one attribute
// change, then setPrototypeOf. BTwin has B's exact content, so it shares B's
// canonical list and must not see B's changes. Sub adds class fields over an
// image prototype. Allocation and `gc()` (where the runtime has it) between
// the steps run minor and full collections (and evacuations under the
// scheduled moving GC); every key and value is read back at the end.
// The run-time keys are longer than a short string and never spelled in this
// source, and the symbols are held by nothing else: each lives on the heap
// and only the prototype's own key list reaches it.
class A {
  constructor() {}
  m() {
    return "A.m";
  }
  n() {
    return "A.n";
  }
  get g() {
    return "A.g";
  }
  o() {
    return "A.o";
  }
}
class B {
  constructor() {}
  p() {
    return "B.p";
  }
  q() {
    return "B.q";
  }
}
class BTwin {
  constructor() {}
  p() {
    return "T.p";
  }
  q() {
    return "T.q";
  }
}
class Base2 {
  r() {
    return "Base2.r";
  }
}
class Sub extends A {
  f1 = "f1";
  f2: number;
  constructor(v: number) {
    super();
    this.f2 = v;
  }
  s() {
    return "Sub.s " + this.f1 + this.f2;
  }
}
const descOf = (o: any) =>
  Reflect.ownKeys(o)
    .map((k) => {
      const d = Object.getOwnPropertyDescriptor(o, k)!;
      const name = typeof k === "symbol" ? "sym(" + k.description + ")" : k;
      const v = d.get ? "get" : typeof d.value === "function" ? "fn" : String(d.value);
      return name + "=" + v + ":" + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : "");
    })
    .join(" ");
// A full collection where the runtime has one (`gc`, as node --expose-gc);
// node without the flag skips it, and the output does not depend on it.
declare const gc: undefined | (() => void);
const fullGc = () => {
  if (typeof gc === "function") gc();
};
function churn(n: number, seed: number) {
  let keep: any = null;
  for (let i = 0; i < n; i++) {
    keep = { v: i + seed, next: i % 64 === 0 ? null : keep, s: "churn_payload_string_" + (i + seed) };
  }
  return keep.v;
}
const out: string[] = [];
const a0 = new A();
const b0 = new B();
const t0 = new BTwin();
out.push("birth A " + descOf(A.prototype));
out.push("birth B " + descOf(B.prototype));
out.push("birth T " + descOf(BTwin.prototype));
churn(200000, 1);
// A: delete, then fresh heap-string keys and a Symbol into the freed room.
delete (A.prototype as any).n;
for (let i = 0; i < 3; i++) (A.prototype as any)["a_runtime_computed_key_" + i * 7] = "va" + i * 11;
for (let i = 0; i < 2; i++) (A.prototype as any)[Symbol("symA" + i)] = "vsymA" + i;
churn(200000, 2);
fullGc();
Object.defineProperty(A.prototype, "m", { enumerable: true, writable: false });
Object.defineProperty(A.prototype, Object.getOwnPropertyNames(A.prototype)[5], { enumerable: false, value: "va-redef" });
Object.defineProperty(A.prototype, "fresh" + churn(10, 3), { value: "vf", enumerable: true, configurable: true });
// B: no delete; the additions extend B's shared list.
for (let i = 0; i < 3; i++) (B.prototype as any)["b_runtime_computed_key_" + i * 5] = "vb" + i * 13;
for (let i = 0; i < 2; i++) (B.prototype as any)[Symbol("symB" + i)] = "vsymB" + i;
Object.defineProperty(B.prototype, "q", { enumerable: true });
churn(200000, 4);
fullGc();
// Prototype swaps and class fields over an image prototype.
Object.setPrototypeOf(B.prototype, Base2.prototype);
const subs: any[] = [];
for (let i = 0; i < 5; i++) subs.push(new Sub(i));
churn(400000, 5);
fullGc();
churn(100000, 6);
fullGc();
out.push("after A " + descOf(A.prototype));
out.push("after B " + descOf(B.prototype));
out.push("after T " + descOf(BTwin.prototype));
out.push("after Sub " + descOf(Sub.prototype) + " | " + descOf(subs[3]));
out.push(
  [
    a0.m(),
    (a0 as any).n,
    a0.g,
    a0.o(),
    Object.getOwnPropertySymbols(A.prototype).map((s) => (a0 as any)[s]).join(","),
    Object.keys(A.prototype).map((k) => (a0 as any)[k] === (A.prototype as any)[k]).join(","),
  ].join(" ")
);
out.push(
  [b0.p(), b0.q(), Object.getOwnPropertySymbols(B.prototype).map((s) => (b0 as any)[s]).join(","), (b0 as any).r(), Object.keys(B.prototype).map((k) => (typeof (b0 as any)[k] === "function" ? "fn" : (b0 as any)[k])).join(",")].join(" ")
);
out.push([t0.p(), t0.q(), Object.getOwnPropertySymbols(BTwin.prototype).length, (t0 as any).r, Object.keys(BTwin.prototype).length].join(" "));
out.push(subs.map((s) => s.s() + "/" + s.m() + "/" + s[Object.keys(A.prototype)[2]] + "/" + (s instanceof A)).join(" "));
out.push(JSON.stringify(Object.keys(A.prototype)) + " " + JSON.stringify(Object.keys(B.prototype)));
for (const l of out) console.log(l);
