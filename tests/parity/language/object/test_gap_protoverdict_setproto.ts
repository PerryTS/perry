// Fills on receivers whose prototype link changes between adds, on
// Object.create(null) receivers, and through __proto__ keys, all before
// %Object.prototype% is touched by name.
function add(o: any, i: number): void {
  o.a = i;
  o.b = i + 1;
  o.c = i + 2;
  o.d = i + 3;
}
function show(tag: string, o: any): void {
  const own = Reflect.ownKeys(o).map(String).join(",");
  console.log(tag, own, o.a, o.b, o.c, o.d, Object.getPrototypeOf(o) === null);
}
const n: any = Object.create(null);
add(n, 1);
show("null-proto", n);
for (let i = 0; i < 3; i++) {
  const m: any = Object.create(null);
  m.b = i;
  add(m, i);
  show("null-loop" + i, m);
}

const log: string[] = [];
const P = {
  set c(v: any) {
    log.push("P.c=" + v);
  },
};
const t: any = {};
t.a = 1;
Object.setPrototypeOf(t, P);
t.b = 2;
t.c = 3;
t.d = 4;
show("to-setter-proto", t);
console.log("log", log.join("|"));
Object.setPrototypeOf(t, null);
t.c = 30;
show("to-null", t);
Object.setPrototypeOf(t, Object.prototype);
const u: any = {};
u.a = 1;
Object.setPrototypeOf(u, null);
add(u, 5);
show("u-null", u);
Object.setPrototypeOf(u, Object.prototype);
u.e = 6;
show("u-back", u);

const lit: any = { __proto__: P, a: 1 };
lit.b = 2;
lit.c = 3;
show("literal-proto", lit);
console.log("log2", log.join("|"));
const assign: any = {};
assign.a = 1;
assign.__proto__ = P;
assign.c = 7;
assign.d = 8;
show("assign-proto", assign);
console.log("log3", log.join("|"));
const own: any = {};
Object.defineProperty(own, "__proto__", { value: 5, enumerable: true, writable: true, configurable: true });
add(own, 9);
console.log("own-proto", JSON.stringify(own), Object.getPrototypeOf(own) === Object.prototype);
const frozenProto = Object.freeze({ c: "frozen" });
const f: any = Object.create(frozenProto);
add(f, 11);
console.log("frozen-proto", JSON.stringify(f), Object.hasOwn(f, "c"));
const pk = ["__", "proto", "__"].join("");
const dyn: any = {};
dyn.a = 1;
dyn[pk] = P;
dyn.c = 9;
dyn.b = 2;
show("dyn-proto", dyn);
console.log("log4", log.join("|"));
function fill(o: any, k: string, v: any): void {
  o[k] = v;
}
for (let i = 0; i < 3; i++) {
  const w: any = {};
  fill(w, "a", i);
  fill(w, pk, i === 1 ? P : null);
  fill(w, "c", i);
  show("fill-proto" + i, w);
}
console.log("log5", log.join("|"));
