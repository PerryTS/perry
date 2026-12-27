// The keys a literal defines before its first spread keep their order and values, whatever the
// spread and the later keys define again.
const show = (label: string, o: any): void =>
  console.log(label, Reflect.ownKeys(o).map((k) => String(k) + "=" + String(o[k])).join(" "));
const log: string[] = [];
const say = (name: string, value: any = name): any => (log.push(name), value);
const plain = { b: "B", x: "X" };
const getter = { get b() { log.push("get b"); return "G"; }, y: "Y" };

for (let round = 0; round < 3; round++) {
  show("plain", { a: 1, b: 2, ...plain });
  show("getter", { a: 1, b: 2, ...getter, c: 3 });
  show("many after", { a: 1, ...plain, c: 3, d: 4, e: 5, f: 6, a: 7 } as any);
  show("nothing", { a: 1, b: 2, ...null, ...undefined, ...5 as any });
  show("array", { a: 1, ...["p", "q"], b: 2 });
  show("views", { a: 1, ...new Float64Array([0.5, 1.5]), ...new Uint8Array([7]) });
  show("index first", { 1: "one", a: 1, ...["p", "q", "r"] });
  show("index later", { a: 1, 1: "one", ...["p"], 0: "zero" } as any);
  show("repeated", { a: 1, b: 2, a: 3, ...plain, b: 4 } as any);
  show("computed", { a: 1, [say("key", "k")]: say("value"), ...plain });
  show("proto name", { a: 1, ["__proto__"]: 2, ...plain });
  show("order", { a: say("first"), b: say("second"), ...say("source", plain), c: say("last") });
}
console.log(log.join());

const holder: any = { a: 1, m() { return this.a; }, f: () => 5, ...plain };
console.log(holder.m(), holder.f(), holder.m.name, holder.f.name, Object.getPrototypeOf(holder) === Object.prototype);

// Values that allocate, stored while the object is being built.
let total = 0;
for (let i = 0; i < 20000; i++) {
  const o: any = { a: [i], b: "text " + i, c: { i }, ...(i % 2 ? plain : getter), d: [i, i] };
  total += o.a[0] + o.c.i + o.d[1] + o.b.length;
}
console.log(total);
