// `receiver.toString(arg)` is an ordinary method call unless the receiver is a
// Number, a BigInt or a Buffer: the receiver's own, class or inherited method
// gets the argument as it is, and the call has the method's own result.
const args = (...a: any[]) => a.map((x) => typeof x + ":" + String(x)).join(",") + "#" + a.length;
class M { toString(...a: any[]): any { return "M(" + args(...a) + ")"; } }
class I extends M {}
class O extends M { toString(...a: any[]): any { return "O(" + super.toString(...a) + ")"; } }
class Bare { x = 1; }
class Sub extends Bare { toString(e?: any) { return "Sub " + e; } }
class F { toString = (...a: any[]) => "F(" + args(...a) + ")"; }
class G { get toString(): any { return (...a: any[]) => "G(" + args(...a) + ")"; } }
class Ret { toString(r?: any): any { return r === undefined ? 0 : r; } }
class D extends Date { toString(f?: any) { return "D " + f; } }
class E2 extends Error { toString(f?: any) { return "E " + f; } }
const own: any = { toString(...a: any[]) { return "own(" + args(...a) + ")"; } };
const late: any = {};
late.toString = function (x: any) { return "late " + x + (this === late); };
const tag = (name: string, v: any) => { v.toString = (x: any) => name + " " + x; return v; };
const receivers: [string, any][] = [
  ["class", new M()], ["inherited", new I()], ["override", new O()], ["bare", new Bare()], ["sub", new Sub()], ["field", new F()],
  ["getter", new G()], ["result", new Ret()], ["date class", new D(0)], ["error class", new E2("m")], ["own", own], ["late", late],
  ["proto", Object.create(own)], ["array", tag("array", [1, 2])], ["function", tag("function", () => 1)], ["date", tag("date", new Date(0))],
  ["map", tag("map", new Map())], ["error", tag("error", new Error("m"))], ["regexp", tag("regexp", /x/)], ["promise", tag("promise", Promise.resolve(1))],
  ["proxy", new Proxy({}, { get: (_t, k) => (k === "toString" ? (x: any) => "proxy " + x : undefined) })],
  ["plain", {}], ["list", [255, 1]], ["plain error", new Error("m")], ["plain regexp", /y/g], ["symbol", Symbol("s")], ["string", "abc"], ["boolean", true],
  ["boxed string", Object("x")], ["number", 255], ["fraction", 0.5], ["bigint", 255n], ["boxed number", Object(255)], ["bytes", new Uint8Array([1, 2])],
  ["undefined", undefined], ["null", null],
];
const show = (label: string, f: () => any) => {
  let r: any;
  try { r = f(); } catch (e: any) { r = "threw " + e.name; }
  console.log(label, typeof r, typeof r === "object" ? JSON.stringify(r) : String(r));
};
const buffer: any = Buffer.from("hi"), encoding: string = ["base64"][0];
show("buffer", () => [buffer.toString("hex"), buffer.toString("latin1"), buffer.toString(encoding), buffer.toString(undefined), buffer.toString("utf8", 1), buffer.toString()]);
const any16: any = "16", hex: string = ["hex"][0];
for (const [name, r] of receivers) {
  show(name + " literal", () => r.toString("16"));
  show(name + " encoding", () => r.toString("hex"));
  show(name + " string", () => r.toString(hex));
  show(name + " any", () => r.toString(any16));
  show(name + " template", () => r.toString(`${1}6`));
  show(name + " concat", () => r.toString("1" + "6"));
  show(name + " number", () => r.toString(16));
  show(name + " undefined", () => r.toString(undefined));
  show(name + " optional", () => r?.toString("16"));
  show(name + " computed", () => r["toString"]("16"));
  show(name + " spread", () => r.toString(...["16"]));
  show(name + " two", () => r.toString("16", 4));
  show(name + " none", () => r.toString());
}

// Receivers with a static type, and results used without a string conversion.
const m = new M(), i = new I(), o = new O(), f = new F(), g = new G(), n = new Ret();
const lit = { k: 1, toString(e?: any) { return "lit " + e + this.k; } };
const arrow = { toString: (e?: any) => ({ e }) as any };
show("typed", () => [m.toString("16"), i.toString("16"), o.toString("16"), f.toString("16"), g.toString("16"), n.toString("16"), lit.toString("16"), arrow.toString("16")]);
show("typed", () => [m.toString(16), i.toString(16), o.toString(16), f.toString(16), g.toString(16), n.toString(16), lit.toString(16), arrow.toString(16)]);
const viaBase = (b: Bare, e: string) => (b as any).toString(e);
show("base type", () => [viaBase(new Sub(), "k"), viaBase(new Bare(), "k")]);
const add = (x: any) => x.toString(16) + 1, addText = (x: any) => x.toString("16") + 1;
show("sum", () => [add(n), add(255), add("z"), addText(n), addText(255), addText({}), addText([7])]);
show("calls", () => { let calls = 0; const c: any = { toString: () => ++calls }; c.toString(1); c.toString("a"); return calls; });
show("order", () => { const log: string[] = []; const c: any = { toString: (x: any) => log.push("call " + x) }; const at = (x: any) => (log.push("arg"), x); c.toString(at("a")); c.toString(at(2)); return log; });
for (const a of [1, "a"]) show("throw", () => ({ toString(x: any) { throw new RangeError("t" + x); } }) .toString(a));
