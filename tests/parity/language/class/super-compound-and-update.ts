// `super.x op= v`, `super.x ??= v`, `super.x++` (ECMA-262 13.4, 13.15.2): read from the parent,
// written with the current `this`; the key expression runs once.
let log: any[] = [];
const w: any = "w";
class P {
  get w(): any { return 5; }
  set w(v: any) { log.push("proto=" + String(v)); }
  static get w(): any { return 6; }
  static set w(v: any) { log.push("static=" + String(v)); }
  get big(): any { return 9007199254740993n; }
  set big(v: any) { log.push(typeof v + " " + String(v)); }
  get text(): any { return "41"; }
  set text(v: any) { log.push(typeof v + " " + v); }
  get symbol(): any { return Symbol("q"); }
}
function name(f: any): any { try { return f(); } catch (e: any) { return e.name; } }
function key(): any { log.push("key"); return "w"; }
class A extends P {
  field: any = super.w++;
  arrow: any = () => ++super.w;
  made: any;
  static field: any = --super.w;
  static arrow: any = () => super[w]++;
  static made: any;
  static { this.made = super.w-- + (() => super.w++)(); }
  constructor() { super(); this.made = super.w++ + (() => (super.w += 10))(); }
  updates(): any {
    return [super.w++, ++super.w, super.w--, --super.w, super[w]++, --super[w], super.big++, --super.big, super.text++, --super.text].map(String).join();
  }
  assigns(): any {
    const r = [super.w += 1, super[w] -= 1, super.w **= 2, super.w &&= 7, super.w ||= 8, super.w ??= 9, (super.w as any) += "x"];
    return r.join();
  }
  keys(): void { super[key()]++; --super[key()]; super[key()] += (log.push("value"), 1); super[key()] ??= 1; }
  errors(): any { return [name(() => super.symbol++), name(() => --super.symbol)].join(); }
  own(): any { (super.nope as any)++; (super.other as any) ??= 4; return [(this as any).nope, (this as any).other].join(); }
  async later(): Promise<any> { await 0; return super.w++ + (await (async () => { await 0; return ++super.w; })()); }
  *steps(): any { yield super.w++; super[yield 1]++; }
  get accessor1(): any { return super.w++; }
  static updates(): any { return [super.w++, --super[w], (super.w += 1)].join(); }
}
function flush(title: string, ...v: any[]): void { console.log(title, ...v, "|", log.join()); log = []; }
flush("class", (A as any).field, (A as any).made);
const a: any = new A();
flush("new", a.field, a.made);
flush("arrows", a.arrow(), (A as any).arrow());
flush("updates", a.updates());
flush("assigns", a.assigns());
a.keys();
flush("keys");
flush("errors", a.errors());
flush("own", a.own());
flush("later", await a.later());
const steps = a.steps();
steps.next(); steps.next(); steps.next("w");
flush("steps");
flush("accessor", a.accessor1);
flush("static", A.updates());
const o: any = { __proto__: { w: 3 }, f() { return [super.w++, this.w, ++super.w, super.w, (() => super.w--)()].join(); } };
flush("object", o.f(), o.w);
function make(Q: any): any { class R extends Q { v: any = super.w++; static s: any = () => ++super.w; } return R; }
class P2 extends P { get w(): any { return 50; } set w(v: any) { log.push("second=" + v); } }
const M1 = make(P), M2 = make(P2);
flush("twice", new M1().v, new M2().v, M1.s(), M2.s());
export {};
